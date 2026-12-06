//! Kinora's media server: a REST API over the same library database the
//! desktop app uses, so a library scanned on one computer can be browsed and
//! played from others.
//!
//! Security model (see TD-14 in TECHNICAL_DECISIONS.md):
//! - It listens on `127.0.0.1` by default. Another address is accepted only
//!   with `--allow-lan` **and** once an administrator with a password exists
//!   ([`check_bind`]). It is never meant to be reachable from the internet.
//! - Every endpoint except `/api/health` and `/api/auth/login` needs a
//!   session token (`Authorization: Bearer …`). Tokens are not accepted in
//!   URLs, so they do not end up in logs or browser history.
//! - Accounts: see [`auth`]. Per-user state (watched, resume points,
//!   favourites, history) is kept per account through
//!   [`kinora_db::Database::for_user`].
//! - Non-administrators never see paths on the server's disk.

pub mod auth;
pub mod transcode;

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{
    ConnectInfo, DefaultBodyLimit, FromRequestParts, Path as UrlPath, Query, Request, State,
};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use kinora_core::AppPaths;
use kinora_db::{Database, DbError, ItemDetail, ItemQuery, ItemSummary, PositionUpdate, User};
use kinora_network::{CredentialStore, KeyringStore, SavedShare, Shares};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tower_http::set_header::SetResponseHeaderLayer;

pub use auth::Throttle;

pub struct AppState {
    pub db: Database,
    pub paths: AppPaths,
    pub throttle: Throttle,
    pub transcoder: transcode::Transcoder,
    /// Saved network locations, connected when a file on one is first
    /// streamed; passwords come from `credentials`.
    shares: tokio::sync::OnceCell<Shares>,
    credentials: Arc<dyn CredentialStore>,
    /// Reads files on shares from the local stream proxy.
    proxy_client: reqwest::Client,
}

impl AppState {
    /// State for serving `db`, with ffmpeg found as the desktop app finds
    /// it and at most `max_transcodes` HLS sessions at once.
    pub fn new(db: Database, paths: AppPaths, max_transcodes: usize) -> Self {
        let transcoder = transcode::Transcoder::new(
            paths.root().join("cache").join("transcode"),
            kinora_media::tool_path("ffmpeg"),
            max_transcodes,
        );
        Self {
            db,
            paths,
            throttle: Throttle::default(),
            transcoder,
            shares: tokio::sync::OnceCell::new(),
            credentials: Arc::new(KeyringStore),
            proxy_client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("the HTTP client can be built"),
        }
    }

    /// Read share passwords from `store` instead of the OS keychain.
    pub fn with_credentials(mut self, store: Arc<dyn CredentialStore>) -> Self {
        self.credentials = store;
        self
    }

    /// The proxy URL of a file on a saved network location.
    async fn share_url(&self, location: &str) -> ApiResult<String> {
        let shares = self
            .shares
            .get_or_try_init(|| Shares::with_store(self.credentials.clone()))
            .await
            .map_err(|e| ApiError::Internal(format!("the stream proxy could not start: {e}")))?;
        let sources = self.db.list_network_sources().await?;
        let saved: Vec<SavedShare<'_>> = sources
            .iter()
            .map(|s| SavedShare {
                id: s.id,
                name: &s.name,
                kind: &s.kind,
                uri: &s.uri,
                username: s.username.as_deref(),
                credential_ref: s.credential_ref.as_deref(),
            })
            .collect();
        match shares.stream_url(&saved, location) {
            Ok(Some((_, url))) => Ok(url),
            Ok(None) => Err(ApiError::Upstream(
                "no saved network location holds this file".into(),
            )),
            Err(e) => Err(ApiError::Upstream(e.to_string())),
        }
    }
}

pub type Shared = Arc<AppState>;

// ---------------------------------------------------------------- errors

#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    /// The same answer for an unknown name and a wrong password.
    BadCredentials,
    Forbidden(&'static str),
    NotFound(String),
    Invalid(String),
    TooMany(u64),
    /// A network share the file is on could not be read.
    Upstream(String),
    /// The server has no capacity for this now.
    Busy(String),
    Internal(String),
}

impl From<DbError> for ApiError {
    fn from(e: DbError) -> Self {
        match e {
            DbError::NotFound { .. } => ApiError::NotFound(e.to_string()),
            DbError::Invalid(m) => ApiError::Invalid(m),
            other => ApiError::Internal(other.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            ApiError::Unauthorized => (StatusCode::UNAUTHORIZED, "sign in first".to_string()),
            ApiError::BadCredentials => (
                StatusCode::UNAUTHORIZED,
                "wrong user name or password".to_string(),
            ),
            ApiError::Forbidden(m) => (StatusCode::FORBIDDEN, m.to_string()),
            ApiError::NotFound(m) => (StatusCode::NOT_FOUND, m),
            ApiError::Invalid(m) => (StatusCode::BAD_REQUEST, m),
            ApiError::Upstream(m) => (StatusCode::BAD_GATEWAY, m),
            ApiError::Busy(m) => (StatusCode::SERVICE_UNAVAILABLE, m),
            ApiError::TooMany(secs) => {
                let mut r = (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "error": "too many failed sign-ins; try again later" })),
                )
                    .into_response();
                r.headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(secs.max(1)));
                return r;
            }
            ApiError::Internal(m) => {
                tracing::error!(error = %m, "request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal error".to_string(),
                )
            }
        };
        let mut r = (status, Json(json!({ "error": message }))).into_response();
        if status == StatusCode::UNAUTHORIZED {
            r.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        r
    }
}

type ApiResult<T> = Result<T, ApiError>;

// ---------------------------------------------------------------- auth extractors

/// The signed-in user of a request, with a database handle for them.
pub struct Session {
    pub user: User,
    pub db: Database,
    token_hash: Vec<u8>,
}

impl FromRequestParts<Shared> for Session {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Shared,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.len() <= 128)
            .ok_or(ApiError::Unauthorized)?;
        let token_hash = auth::token_hash(token);
        let user = state
            .db
            .session_user(&token_hash)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        Ok(Session {
            db: state.db.for_user(user.id),
            user,
            token_hash,
        })
    }
}

/// A signed-in administrator.
pub struct Admin(pub Session);

impl FromRequestParts<Shared> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Shared,
    ) -> Result<Self, Self::Rejection> {
        let s = Session::from_request_parts(parts, state).await?;
        if !s.user.is_admin {
            return Err(ApiError::Forbidden("only an administrator can do this"));
        }
        Ok(Admin(s))
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))
}

// ---------------------------------------------------------------- handlers

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "name": "Kinora", "version": env!("CARGO_PKG_VERSION") }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginBody {
    name: String,
    password: String,
    client: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginReply {
    token: String,
    user: User,
    expires_in: i64,
}

async fn login(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<LoginBody>,
) -> ApiResult<Json<LoginReply>> {
    let ip = peer.ip();
    let name = body.name.trim().to_string();
    if let Some(wait) = state.throttle.retry_after(ip, &name) {
        return Err(ApiError::TooMany(wait.as_secs()));
    }
    let found = state.db.user_for_sign_in(&name).await?;
    let password = body.password;
    let user = blocking(move || match found {
        Some((user, hash)) if auth::verify_password(&password, &hash) => Some(user),
        Some(_) => None,
        None => {
            auth::verify_nothing(&password);
            None
        }
    })
    .await?;
    let Some(user) = user else {
        state.throttle.failed(ip, &name);
        tracing::info!(%ip, "failed sign-in");
        return Err(ApiError::BadCredentials);
    };
    state.throttle.succeeded(ip, &name);
    let token = auth::new_token();
    state
        .db
        .create_session(
            user.id,
            &auth::token_hash(&token),
            body.client.as_deref(),
            auth::SESSION_SECS,
        )
        .await?;
    let _ = state.db.prune_sessions().await;
    tracing::info!(user = %user.name, %ip, "signed in");
    Ok(Json(LoginReply {
        token,
        user,
        expires_in: auth::SESSION_SECS,
    }))
}

async fn logout(State(state): State<Shared>, s: Session) -> ApiResult<StatusCode> {
    state.db.delete_session(&s.token_hash).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(s: Session) -> Json<User> {
    Json(s.user)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PasswordBody {
    current: String,
    new: String,
}

/// Change one's own password; every session of the account ends.
async fn change_password(
    State(state): State<Shared>,
    s: Session,
    Json(b): Json<PasswordBody>,
) -> ApiResult<StatusCode> {
    auth::check_new_password(&b.new).map_err(ApiError::Invalid)?;
    let (_, hash) = state
        .db
        .user_for_sign_in(&s.user.name)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let new = b.new;
    let current = b.current;
    let new_hash = blocking(move || {
        if auth::verify_password(&current, &hash) {
            auth::hash_password(&new).map(Some)
        } else {
            Ok(None)
        }
    })
    .await?
    .map_err(|e| ApiError::Internal(e.to_string()))?
    .ok_or_else(|| ApiError::Invalid("the current password is wrong".into()))?;
    state.db.set_password_hash(s.user.id, &new_hash).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_users(State(state): State<Shared>, _: Admin) -> ApiResult<Json<Vec<User>>> {
    Ok(Json(state.db.list_users().await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewUser {
    name: String,
    password: String,
    #[serde(default)]
    is_admin: bool,
}

async fn create_user(
    State(state): State<Shared>,
    _: Admin,
    Json(b): Json<NewUser>,
) -> ApiResult<(StatusCode, Json<User>)> {
    auth::check_new_password(&b.password).map_err(ApiError::Invalid)?;
    let password = b.password;
    let hash = blocking(move || auth::hash_password(&password))
        .await?
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let user = state.db.create_user(&b.name, &hash, b.is_admin).await?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn delete_user(
    State(state): State<Shared>,
    Admin(s): Admin,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<StatusCode> {
    if id == s.user.id {
        return Err(ApiError::Invalid(
            "you cannot delete your own account".into(),
        ));
    }
    state.db.delete_user(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryView {
    id: i64,
    name: String,
    kind: kinora_core::LibraryKind,
    /// Folders on the server; administrators only.
    #[serde(skip_serializing_if = "Option::is_none")]
    folders: Option<Vec<String>>,
}

async fn libraries(s: Session) -> ApiResult<Json<Vec<LibraryView>>> {
    let admin = s.user.is_admin;
    Ok(Json(
        s.db.list_libraries()
            .await?
            .into_iter()
            .map(|l| LibraryView {
                id: l.id,
                name: l.name,
                kind: l.kind,
                folders: admin.then(|| l.folders.into_iter().map(|f| f.path).collect()),
            })
            .collect(),
    ))
}

const MAX_PAGE: i64 = 500;

async fn query_items(
    s: Session,
    Json(mut q): Json<ItemQuery>,
) -> ApiResult<Json<Vec<ItemSummary>>> {
    q.limit = Some(q.limit.unwrap_or(100).clamp(1, MAX_PAGE));
    Ok(Json(s.db.list_items(&q).await?))
}

/// The file name of a path or URL, for users who may not see paths.
fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|p| !p.is_empty())
        .unwrap_or(path)
        .to_string()
}

async fn item_detail(s: Session, UrlPath(id): UrlPath<i64>) -> ApiResult<Json<ItemDetail>> {
    let mut detail = s.db.item_detail(id).await?;
    if !s.user.is_admin {
        for f in &mut detail.files {
            f.file.path = file_name(&f.file.path);
            for sub in &mut f.subtitles {
                sub.path = file_name(&sub.path);
            }
        }
    }
    Ok(Json(detail))
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<i64>,
}

async fn continue_watching(
    s: Session,
    Query(l): Query<Limit>,
) -> ApiResult<Json<Vec<ItemSummary>>> {
    Ok(Json(
        s.db.items_in_progress(l.limit.unwrap_or(20).clamp(1, 100))
            .await?,
    ))
}

async fn next_up(s: Session, Query(l): Query<Limit>) -> ApiResult<Json<Vec<ItemSummary>>> {
    Ok(Json(
        s.db.next_up(l.limit.unwrap_or(20).clamp(1, 100)).await?,
    ))
}

#[derive(Deserialize)]
struct Flag {
    value: bool,
}

async fn set_watched(
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(f): Json<Flag>,
) -> ApiResult<StatusCode> {
    s.db.item_summary(id).await?;
    s.db.set_watched(id, f.value).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_favorite(
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(f): Json<Flag>,
) -> ApiResult<StatusCode> {
    s.db.item_summary(id).await?;
    s.db.set_favorite(id, f.value).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    position_ms: i64,
    duration_ms: Option<i64>,
    /// The file played to its end (or far enough to count as watched).
    #[serde(default)]
    finished: bool,
}

/// Report how far an item has been played (in the file the server streams
/// for it).
async fn report_progress(
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(p): Json<Progress>,
) -> ApiResult<StatusCode> {
    let (file_id, path) = s.db.playable_file(id).await?;
    if p.finished {
        s.db.clear_position(&path).await?;
        s.db.set_watched(id, true).await?;
    } else {
        s.db.save_position(&PositionUpdate {
            location: &path,
            file_id: Some(file_id),
            position_ms: p.position_ms.max(0),
            duration_ms: p.duration_ms.filter(|d| *d > 0),
            audio_track: None,
            subtitle_track: None,
            subtitle_delay_ms: 0,
            audio_delay_ms: 0,
        })
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Serve a file below `root` with range support, or 404.
async fn serve_below(root: &Path, file: &Path, req: Request) -> ApiResult<Response> {
    let (Ok(root), Ok(file)) = (root.canonicalize(), file.canonicalize()) else {
        return Err(ApiError::NotFound("file not found".into()));
    };
    if !file.starts_with(&root) || !file.is_file() {
        return Err(ApiError::NotFound("file not found".into()));
    }
    // ServeFile cannot fail (its error type is Infallible).
    let response = ServeFile::new(file)
        .oneshot(req)
        .await
        .unwrap_or_else(|never| match never {});
    Ok(response.into_response())
}

/// An item's poster, backdrop or other selected image.
async fn item_image(
    State(state): State<Shared>,
    s: Session,
    UrlPath((id, kind)): UrlPath<(i64, String)>,
    req: Request,
) -> ApiResult<Response> {
    let item = s.db.item_summary(id).await?;
    let rel = match kind.as_str() {
        "poster" => item.poster,
        "backdrop" => item.backdrop,
        _ => return Err(ApiError::NotFound("unknown image kind".into())),
    }
    .ok_or_else(|| ApiError::NotFound("the item has no such image".into()))?;
    // Images live in the data folder's cache; nothing else is served.
    let cache = state.paths.root().join("cache");
    serve_below(&cache, &state.paths.root().join(rel), req).await
}

/// Direct play: the item's file (the user's chosen version, else the best
/// one), with range requests.
async fn stream_item(
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<i64>,
    req: Request,
) -> ApiResult<Response> {
    let (_, path) = s.db.playable_file(id).await?;
    if kinora_core::remote::is_remote(&path) {
        let range = req.headers().get(header::RANGE).cloned();
        return stream_from_share(&state, &path, range).await;
    }
    let file = PathBuf::from(&path);
    let Some(dir) = file.parent() else {
        return Err(ApiError::NotFound("file not found".into()));
    };
    // The path comes from the library, not from the request; checking that
    // it is a regular file is enough.
    serve_below(dir, &file, req).await
}

/// Pass a request for a file on a network share through the local stream
/// proxy, keeping its range and the proxy's answer headers.
async fn stream_from_share(
    state: &AppState,
    location: &str,
    range: Option<HeaderValue>,
) -> ApiResult<Response> {
    let url = state.share_url(location).await?;
    let mut upstream = state.proxy_client.get(&url);
    if let Some(range) = range {
        upstream = upstream.header(header::RANGE, range);
    }
    let answer = upstream
        .send()
        .await
        .map_err(|e| ApiError::Upstream(e.without_url().to_string()))?;
    let status = answer.status();
    if status == StatusCode::NOT_FOUND {
        return Err(ApiError::NotFound("file not found on the share".into()));
    }
    if status == StatusCode::FORBIDDEN {
        // What the proxy answers when the share refuses the saved login.
        return Err(ApiError::Upstream(
            "the share refused the saved user name or password, or this file".into(),
        ));
    }
    if !(status.is_success() || status == StatusCode::RANGE_NOT_SATISFIABLE) {
        return Err(ApiError::Upstream(format!("the share answered {status}")));
    }
    let mut response = Response::builder().status(status);
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
        header::LAST_MODIFIED,
    ] {
        if let Some(v) = answer.headers().get(&name) {
            response = response.header(name, v.clone());
        }
    }
    response
        .body(Body::from_stream(answer.bytes_stream()))
        .map_err(|e| ApiError::Internal(e.to_string()))
}

/// The local file of an item's playable version and its streams.
/// A file on a share is read through the local stream proxy.
async fn local_source(
    state: &AppState,
    s: &Session,
    id: i64,
) -> ApiResult<(PathBuf, transcode::Source)> {
    let (file_id, path) = s.db.playable_file(id).await?;
    let input = if kinora_core::remote::is_remote(&path) {
        state.share_url(&path).await?
    } else if std::path::Path::new(&path).is_file() {
        path
    } else {
        return Err(ApiError::NotFound("the file is missing".into()));
    };
    let detail = s.db.item_detail(id).await?;
    let streams = detail
        .files
        .into_iter()
        .find(|f| f.file.id == file_id)
        .map(|f| f.streams)
        .unwrap_or_default();
    let video = streams.iter().find(|st| st.kind == "video");
    let audio = streams.iter().find(|st| st.kind == "audio");
    Ok((
        PathBuf::from(input),
        transcode::Source {
            video_codec: video.and_then(|v| v.codec.clone()),
            video_profile: video.and_then(|v| v.profile.clone()),
            height: video
                .and_then(|v| v.height)
                .and_then(|h| u32::try_from(h).ok()),
            audio_codec: audio.and_then(|a| a.codec.clone()),
        },
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscodeReply {
    session: String,
    /// The playlist to open (with the same Authorization header).
    playlist: String,
    plan: transcode::Plan,
    /// Seconds into the file where the stream starts.
    start: f64,
}

/// Start an HLS session for an item.
async fn start_transcode(
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(mut req): Json<transcode::Request>,
) -> ApiResult<Json<TranscodeReply>> {
    if !req.start.is_finite() || req.start < 0.0 {
        req.start = 0.0;
    }
    if req.max_height.is_some_and(|h| h < 144) {
        return Err(ApiError::Invalid("maxHeight is at least 144".into()));
    }
    let (input, source) = local_source(&state, &s, id).await?;
    let plan = transcode::plan(&source, &req);
    let session = state
        .transcoder
        .start(s.user.id, id, &input, &plan, &req)
        .await
        .map_err(|e| match e {
            transcode::TranscodeError::Busy => ApiError::Busy(e.to_string()),
            other => ApiError::Internal(other.to_string()),
        })?;
    tracing::info!(user = %s.user.name, item = id, ?plan, "transcode started");
    Ok(Json(TranscodeReply {
        playlist: format!("/api/transcode/{session}/index.m3u8"),
        session,
        plan,
        start: req.start,
    }))
}

async fn transcode_file(
    State(state): State<Shared>,
    s: Session,
    UrlPath((session, name)): UrlPath<(String, String)>,
    req: Request,
) -> ApiResult<Response> {
    let path = state
        .transcoder
        .file(&session, s.user.id, &name)
        .ok_or_else(|| ApiError::NotFound("no such transcode file".into()))?;
    let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut r = serve_below(&root, &path, req).await?;
    if name.ends_with(".m3u8") {
        r.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/vnd.apple.mpegurl"),
        );
    }
    Ok(r)
}

async fn stop_transcode(
    State(state): State<Shared>,
    s: Session,
    UrlPath(session): UrlPath<String>,
) -> ApiResult<StatusCode> {
    if state.transcoder.stop(&session, s.user.id).await {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("no such transcode".into()))
    }
}

async fn not_found() -> ApiError {
    ApiError::NotFound("no such endpoint".into())
}

/// The API router.
pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/me", get(me))
        .route("/api/me/password", post(change_password))
        .route("/api/users", get(list_users).post(create_user))
        .route("/api/users/{id}", delete(delete_user))
        .route("/api/libraries", get(libraries))
        .route("/api/items/query", post(query_items))
        .route("/api/items/continue", get(continue_watching))
        .route("/api/items/next-up", get(next_up))
        .route("/api/items/{id}", get(item_detail))
        .route("/api/items/{id}/watched", put(set_watched))
        .route("/api/items/{id}/favorite", put(set_favorite))
        .route("/api/items/{id}/progress", post(report_progress))
        .route("/api/items/{id}/image/{kind}", get(item_image))
        .route("/api/items/{id}/stream", get(stream_item))
        .route("/api/items/{id}/transcode", post(start_transcode))
        .route("/api/transcode/{session}", delete(stop_transcode))
        .route("/api/transcode/{session}/{file}", get(transcode_file))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .with_state(state)
}

// ---------------------------------------------------------------- binding

/// Whether the server may listen on `addr`. Loopback addresses are always
/// allowed; anything else needs `allow_lan` and an administrator who can
/// sign in.
pub fn check_bind(addr: IpAddr, allow_lan: bool, has_admin: bool) -> Result<(), String> {
    if addr.is_loopback() {
        return Ok(());
    }
    if !allow_lan {
        return Err(format!(
            "{addr} is reachable from other computers; pass --allow-lan to listen there (the server listens on 127.0.0.1 by default)"
        ));
    }
    if !has_admin {
        return Err(
            "create an administrator with a password first (kinora-server add-user NAME --admin), then listen beyond this computer".into(),
        );
    }
    Ok(())
}

/// Listen on `addr` until `shutdown` resolves.
pub async fn serve(
    state: Shared,
    listener: tokio::net::TcpListener,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    // End HLS sessions nobody fetches from any more.
    let reaper = {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(15));
            loop {
                tick.tick().await;
                state.transcoder.reap(transcode::IDLE).await;
            }
        })
    };
    let app = router(state).into_make_service_with_connect_info::<SocketAddr>();
    let _stop_reaper = AbortOnDrop(reaper);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_without_lan_mode_and_an_admin() {
        let lan: IpAddr = "192.168.1.5".parse().unwrap();
        let any: IpAddr = "0.0.0.0".parse().unwrap();
        assert!(check_bind("127.0.0.1".parse().unwrap(), false, false).is_ok());
        assert!(check_bind("::1".parse().unwrap(), false, false).is_ok());
        assert!(check_bind(lan, false, true).is_err());
        assert!(check_bind(any, false, true).is_err());
        assert!(check_bind(lan, true, false).is_err());
        assert!(check_bind(any, true, true).is_ok());
    }

    #[test]
    fn file_names_hide_folders() {
        assert_eq!(
            file_name("/srv/media/Movies/Heat (1995).mkv"),
            "Heat (1995).mkv"
        );
        assert_eq!(file_name(r"D:\Films\Heat.mkv"), "Heat.mkv");
        assert_eq!(file_name("smb://nas/media/a.mkv"), "a.mkv");
    }
}
