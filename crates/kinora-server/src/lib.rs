//! Kinora's media server: a REST API over the same library database the
//! desktop app uses, so a library scanned on one computer can be browsed and
//! played from others.
//!
//! Security model (see TD-14 in TECHNICAL_DECISIONS.md):
//! - It listens on `127.0.0.1` by default. Another address is accepted only
//!   with `--allow-lan` **and** once an administrator with a password exists
//!   ([`check_bind`]). It is never meant to be reachable from the internet.
//! - Every endpoint except `/api/health` and the sign-in and pairing exchanges needs a
//!   session token (`Authorization: Bearer …`). Tokens are not accepted in
//!   URLs. Cast media requests instead use a short-lived, receiver-bound
//!   capability limited to one file. The login token stays on the sender.
//!   The web player exchanges a login for a file-scoped HttpOnly cookie.
//! - Accounts: see [`auth`]. Per-user state (watched, resume points,
//!   favourites, history) is kept per account through
//!   [`kinora_db::Database::for_user`].
//! - Non-administrators never see paths on the server's disk.

pub mod auth;
mod backups;
mod cast;
mod console;
mod devices;
mod handoff;
pub mod hwenc;
pub mod libraries;
mod range;
mod rooms;
pub mod transcode;

use std::collections::HashMap;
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
pub use backups::snapshot;

pub struct AppState {
    pub db: Database,
    pub paths: AppPaths,
    pub throttle: Throttle,
    pub transcoder: transcode::Transcoder,
    monitor: console::metrics::Monitor,
    backups: backups::Backups,
    vaapi: PathBuf,
    check_encoder: tokio::sync::Mutex<()>,
    /// Saved network locations, connected when a file on one is first
    /// streamed; passwords come from `credentials`.
    shares: tokio::sync::OnceCell<Shares>,
    credentials: Arc<dyn CredentialStore>,
    /// Reads files on shares from the local stream proxy.
    proxy_client: reqwest::Client,
    /// Argon2 runs allowed at once (19 MiB and a core each).
    hashing: Arc<tokio::sync::Semaphore>,
    /// Host names accepted besides the ones [`host_allowed`] always takes.
    allowed_hosts: Vec<String>,
    /// The tallest picture the server encodes (`--max-transcode-height`).
    max_transcode_height: Option<u32>,
    /// What each signed-in device is playing, by session (token hash), from
    /// its progress reports.
    playing: std::sync::Mutex<HashMap<Vec<u8>, NowPlaying>>,
    screens: handoff::Screens,
    invitations: devices::Invitations,
    changes: devices::Changes,
    casts: cast::Grants,
    browsers: cast::web::Browsers,
    rooms: rooms::Rooms,
    tv: cast::owned::Sessions,
    delegations: cast::owned::rd::access::Grants,
    listening: std::sync::OnceLock<SocketAddr>,
    torrent_cast: bool,
    stream_slots: Arc<tokio::sync::Semaphore>,
}

/// An item a device reported progress for.
#[derive(Debug, Clone)]
struct NowPlaying {
    user_id: i64,
    user_name: String,
    item_id: i64,
    position_ms: i64,
    duration_ms: Option<i64>,
    updated: std::time::Instant,
}

/// How long a device counts as playing after its last progress report
/// (players report every few seconds while playing).
pub const PLAYING_TTL: std::time::Duration = std::time::Duration::from_secs(90);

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
            backups: backups::Backups::new(paths.backups(), None, 7),
            monitor: Default::default(),
            vaapi: hwenc::DEFAULT_VAAPI_DEVICE.into(),
            check_encoder: Default::default(),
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
            hashing: Arc::new(tokio::sync::Semaphore::new(
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(2)
                    .clamp(1, 8),
            )),
            allowed_hosts: Vec::new(),
            max_transcode_height: None,
            playing: std::sync::Mutex::new(HashMap::new()),
            screens: Default::default(),
            invitations: Default::default(),
            changes: Default::default(),
            casts: Default::default(),
            browsers: Default::default(),
            rooms: Default::default(),
            tv: Default::default(),
            delegations: Default::default(),
            listening: Default::default(),
            torrent_cast: false,
            stream_slots: Arc::new(tokio::sync::Semaphore::new(max_transcodes.clamp(1, 8))),
        }
    }

    fn lock_playing(&self) -> std::sync::MutexGuard<'_, HashMap<Vec<u8>, NowPlaying>> {
        self.playing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Allow signed-in clients to start a public swarm on this server.
    pub fn with_torrent_cast(mut self, enabled: bool) -> Self {
        self.torrent_cast = enabled;
        self
    }

    pub fn with_backups(
        mut self,
        directory: Option<PathBuf>,
        hours: Option<u64>,
        keep: usize,
    ) -> Self {
        self.backups = backups::Backups::new(
            directory.unwrap_or_else(|| self.paths.backups()),
            hours,
            keep,
        );
        self
    }

    pub fn with_video_encoder(mut self, encoder: hwenc::Encoder) -> Self {
        if let hwenc::Encoder::Vaapi(path) = &encoder {
            self.vaapi.clone_from(path);
        }
        self.transcoder.set_encoder(encoder);
        self
    }

    /// Encode no taller than `height` lines (streams that are copied are
    /// not affected).
    pub fn with_max_transcode_height(mut self, height: Option<u32>) -> Self {
        self.max_transcode_height = height;
        self
    }

    /// Also accept requests that name the server `hosts`.
    pub fn with_allowed_hosts(mut self, hosts: Vec<String>) -> Self {
        self.allowed_hosts = hosts
            .into_iter()
            .map(|h| h.trim().trim_end_matches('.').to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        self
    }

    /// A turn to run Argon2. Waits a little for one, then answers that the
    /// server is busy rather than queueing without end.
    async fn hashing(&self) -> ApiResult<tokio::sync::OwnedSemaphorePermit> {
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.hashing.clone().acquire_owned(),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| ApiError::Busy("the server is busy; try again in a moment".into()))
    }

    /// Read share passwords from `store` instead of the OS keychain.
    pub fn with_credentials(mut self, store: Arc<dyn CredentialStore>) -> Self {
        self.credentials = store;
        self
    }

    /// Run `f` with the stream proxy and the saved network locations.
    async fn with_shares<T>(
        &self,
        f: impl FnOnce(&Shares, &[SavedShare<'_>]) -> kinora_network::Result<Option<T>>,
    ) -> ApiResult<T> {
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
        match f(shares, &saved) {
            Ok(Some(found)) => Ok(found),
            Ok(None) => Err(ApiError::Upstream(
                "no saved network location holds this file".into(),
            )),
            Err(e) => {
                // The error names the location and its address, which
                // only an administrator should see: it goes to the log.
                tracing::warn!(error = %e, "a file on a network location could not be read");
                Err(ApiError::Upstream(
                    "the network location holding this file could not be read (the server's log says why)".into(),
                ))
            }
        }
    }

    /// The proxy URL of a file on a saved network location (read in this
    /// process only).
    async fn share_url(&self, location: &str) -> ApiResult<String> {
        self.with_shares(|shares, saved| {
            Ok(shares.stream_url(saved, location)?.map(|(_, url)| url))
        })
        .await
    }

    /// A ticket that opens one file on a saved network location, for
    /// ffmpeg, whose command line other users of the computer can read.
    async fn share_ticket(&self, location: &str) -> ApiResult<kinora_network::Ticket> {
        self.with_shares(|shares, saved| shares.stream_ticket(saved, location))
            .await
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
#[derive(Clone)]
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
    if name.chars().count() > auth::MAX_NAME_CHARS {
        // No account has such a name.
        return Err(ApiError::BadCredentials);
    }
    let attempt = state.throttle.begin(ip, &name).map_err(refused)?;
    let found = state.db.user_for_sign_in(&name).await?;
    let password = body.password;
    let permit = state.hashing().await?;
    let user = blocking(move || {
        let _permit = permit;
        match found {
            Some((user, hash)) if auth::verify_password(&password, &hash) => Some(user),
            Some(_) => None,
            None => {
                auth::verify_nothing(&password);
                None
            }
        }
    })
    .await?;
    let Some(user) = user else {
        attempt.failed();
        tracing::info!(%ip, "failed sign-in");
        return Err(ApiError::BadCredentials);
    };
    attempt.succeeded();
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

fn refused(r: auth::Refused) -> ApiError {
    match r {
        auth::Refused::Wait(wait) => ApiError::TooMany(wait.as_secs().max(1)),
        auth::Refused::Full => ApiError::Busy("too many sign-in attempts; try again later".into()),
    }
}

async fn logout(State(state): State<Shared>, s: Session) -> ApiResult<StatusCode> {
    state.db.delete_session(&s.token_hash).await?;
    state.delegations.sign_out(&s.token_hash);
    state.browsers.sign_out(&s.token_hash);
    state.rooms.sign_out(&s.token_hash);
    state.lock_playing().remove(&s.token_hash);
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    s: Session,
    Json(b): Json<PasswordBody>,
) -> ApiResult<StatusCode> {
    auth::check_new_password(&b.new).map_err(ApiError::Invalid)?;
    // Guessing the current password with a stolen token is throttled like
    // signing in.
    let attempt = state
        .throttle
        .begin(peer.ip(), &s.user.name)
        .map_err(refused)?;
    let (_, hash) = state
        .db
        .user_for_sign_in(&s.user.name)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let new = b.new;
    let current = b.current;
    let permit = state.hashing().await?;
    let new_hash = blocking(move || {
        let _permit = permit;
        if auth::verify_password(&current, &hash) {
            auth::hash_password(&new).map(Some)
        } else {
            Ok(None)
        }
    })
    .await?
    .map_err(|e| ApiError::Internal(e.to_string()))?;
    let Some(new_hash) = new_hash else {
        attempt.failed();
        return Err(ApiError::Invalid("the current password is wrong".into()));
    };
    attempt.succeeded();
    state.db.set_password_hash(s.user.id, &new_hash).await?;
    state.delegations.clear(s.user.id);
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
    let permit = state.hashing().await?;
    let hash = blocking(move || {
        let _permit = permit;
        auth::hash_password(&password)
    })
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
    state.delegations.clear(id);
    state.lock_playing().retain(|_, entry| entry.user_id != id);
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

/// How many items `/api/items/query` would list for `q` over all pages.
async fn count_items(s: Session, Json(q): Json<ItemQuery>) -> ApiResult<Json<i64>> {
    Ok(Json(s.db.count_items(&q).await?))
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
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(p): Json<Progress>,
) -> ApiResult<StatusCode> {
    let (file_id, path) = s.db.playable_file(id).await?;
    {
        let mut playing = state.lock_playing();
        playing.retain(|_, n| n.updated.elapsed() < PLAYING_TTL);
        if p.finished {
            playing.remove(&s.token_hash);
        } else {
            playing.insert(
                s.token_hash.clone(),
                NowPlaying {
                    user_id: s.user.id,
                    user_name: s.user.name.clone(),
                    item_id: id,
                    position_ms: p.position_ms.max(0),
                    duration_ms: p.duration_ms.filter(|d| *d > 0),
                    updated: std::time::Instant::now(),
                },
            );
        }
    }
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayingView {
    user: String,
    /// The name the device signed in with.
    client: Option<String>,
    item_id: i64,
    title: String,
    position_ms: i64,
    duration_ms: Option<i64>,
    /// The server is transcoding it for that account.
    transcoding: bool,
    seconds_ago: u64,
}

/// What every signed-in device is playing now; administrators only.
async fn now_playing(
    State(state): State<Shared>,
    Admin(s): Admin,
) -> ApiResult<Json<Vec<PlayingView>>> {
    let entries: Vec<(Vec<u8>, NowPlaying)> = {
        let mut playing = state.lock_playing();
        playing.retain(|_, n| n.updated.elapsed() < PLAYING_TTL);
        playing
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let transcodes = state.transcoder.sessions();
    let mut out = Vec::with_capacity(entries.len());
    for (token_hash, n) in entries {
        let title =
            s.db.item_detail(n.item_id)
                .await
                .map(|d| d.summary.title)
                .unwrap_or_else(|_| format!("item {}", n.item_id));
        out.push(PlayingView {
            user: n.user_name,
            client: state.db.session_client(&token_hash).await.ok().flatten(),
            item_id: n.item_id,
            title,
            position_ms: n.position_ms,
            duration_ms: n.duration_ms,
            transcoding: transcodes
                .iter()
                .any(|(_, user, item)| *user == n.user_id && *item == n.item_id),
            seconds_ago: n.updated.elapsed().as_secs(),
        });
    }
    out.sort_by(|a, b| {
        a.user
            .to_lowercase()
            .cmp(&b.user.to_lowercase())
            .then(a.title.cmp(&b.title))
    });
    Ok(Json(out))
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
    serve_movie(&state, path, req).await
}

async fn serve_movie(state: &Shared, path: String, mut req: Request) -> ApiResult<Response> {
    // A local file and one on a share are read by different code; the same
    // plain range for both makes them answer the same way.
    let range = req
        .headers_mut()
        .remove(header::RANGE)
        .and_then(|r| range::ByteRange::parse(r.to_str().ok()?));
    if kinora_core::remote::is_remote(&path) {
        return stream_from_share(state, &path, range.map(|r| r.header())).await;
    }
    // A file that is gone is answered with 404 below, not with 416.
    if let Some(range) = range
        && let Ok(size) = tokio::fs::metadata(&path).await.map(|m| m.len())
    {
        match range.within(size) {
            Some(exact) => {
                req.headers_mut().insert(header::RANGE, exact.header());
            }
            None => {
                return Ok((
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [
                        (header::CONTENT_RANGE, format!("bytes */{size}")),
                        (header::ACCEPT_RANGES, "bytes".into()),
                    ],
                )
                    .into_response());
            }
        }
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
    // The proxy reads any part of a file, but only says so when it sends one.
    let mut response = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes");
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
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
) -> ApiResult<(PathBuf, transcode::Source, Option<kinora_network::Ticket>)> {
    let (file_id, path) = s.db.playable_file(id).await?;
    let (input, ticket) = if kinora_core::remote::is_remote(&path) {
        let ticket = state.share_ticket(&path).await?;
        (ticket.url().to_string(), Some(ticket))
    } else if std::path::Path::new(&path).is_file() {
        (path, None)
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
        ticket,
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
    if req.max_height.is_some_and(|h| !(144..=4320).contains(&h)) {
        return Err(ApiError::Invalid("maxHeight is from 144 to 4320".into()));
    }
    if req
        .max_video_kbps
        .is_some_and(|k| !(100..=200_000).contains(&k))
    {
        return Err(ApiError::Invalid(
            "maxVideoKbps is from 100 to 200000".into(),
        ));
    }
    let (input, source, ticket) = local_source(&state, &s, id).await?;
    let plan = transcode::plan(&source, &req).capped(&source, state.max_transcode_height);
    let session = state
        .transcoder
        .start(s.user.id, id, &input, &plan, &req, ticket)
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
        .route("/", get(console::index))
        .route("/web/{file}", get(console::file))
        .route("/api/health", get(health))
        .route("/api/admin/status", get(console::status))
        .route("/api/admin/users/{id}/role", put(console::change_role))
        .route("/api/admin/sessions/{id}", delete(console::revoke))
        .route("/api/admin/cast/{id}", delete(console::end_cast))
        .route("/api/admin/backups", post(console::backup))
        .route("/api/admin/encoder", post(console::encoder))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/me", get(me))
        .route(
            "/api/me/debrid",
            get(cast::owned::rd::access::permissions)
                .put(cast::owned::rd::access::configure)
                .delete(cast::owned::rd::access::revoke),
        )
        .route(
            "/api/me/handoff",
            post(handoff::exchange).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/api/me/devices", get(devices::list))
        .route("/api/me/devices/{id}", delete(devices::revoke))
        .route(
            "/api/me/invite",
            post(devices::invite).delete(devices::cancel),
        )
        .route("/api/auth/pair", post(devices::redeem))
        .route(
            "/api/me/catalogue/changes/{revision}",
            get(devices::changes),
        )
        .route("/api/me/catalogue", post(devices::sync))
        .route(
            "/api/me/catalogue/profile",
            post(devices::profile).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/api/me/catalogue/exchange",
            post(devices::exchange).layer(DefaultBodyLimit::max(192 * 1024)),
        )
        .route(
            "/api/me/cast",
            get(cast::owned::list)
                .post(cast::owned::start)
                .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/api/me/cast/{id}", post(cast::owned::control))
        .route("/api/items/{id}/cast", post(cast::open))
        .route(
            "/api/cast/streams",
            post(cast::open_stream).layer(DefaultBodyLimit::max(6 * 1024 * 1024)),
        )
        .route("/api/cast/{key}", delete(cast::close))
        .route(
            "/api/cast/{key}/{file}",
            get(cast::media).options(cast::options),
        )
        .route("/api/me/password", post(change_password))
        .route("/api/users", get(list_users).post(create_user))
        .route("/api/users/{id}", delete(delete_user))
        .route("/api/playing", get(now_playing))
        .route("/api/libraries", get(libraries))
        .route("/api/items/query", post(query_items))
        .route("/api/items/count", post(count_items))
        .route("/api/items/continue", get(continue_watching))
        .route("/api/items/next-up", get(next_up))
        .route("/api/items/{id}", get(item_detail))
        .route("/api/items/{id}/watched", put(set_watched))
        .route("/api/items/{id}/favorite", put(set_favorite))
        .route("/api/items/{id}/progress", post(report_progress))
        .route("/api/items/{id}/image/{kind}", get(item_image))
        .route("/api/items/{id}/stream", get(stream_item))
        .route("/api/items/{id}/web", post(cast::web::open))
        .route("/api/web/{play}", delete(cast::web::close))
        .route("/web-play/{play}/{file}", get(cast::web::media))
        .route("/api/me/room", post(rooms::request))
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
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            check_host,
        ))
        .with_state(state)
}

/// Whether a request's Host header names this server in a way a web page
/// elsewhere could not arrange (DNS rebinding points a public name the
/// attacker controls at the server, so such names are refused): IP
/// addresses, localhost, names without dots and names under the private
/// suffixes, plus names the administrator allowed.
pub fn host_allowed(host: &str, extra: &[String]) -> bool {
    let host = host.trim();
    if let Some(rest) = host.strip_prefix('[') {
        // [IPv6]:port
        return rest
            .split_once(']')
            .is_some_and(|(ip, _)| ip.parse::<std::net::Ipv6Addr>().is_ok());
    }
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        Some(_) => return false,
        None => host,
    };
    if name.parse::<IpAddr>().is_ok() {
        return true;
    }
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    if name == "localhost" || !name.contains('.') {
        return true;
    }
    [".localhost", ".local", ".home.arpa", ".lan", ".internal"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
        || extra.contains(&name)
}

async fn check_host(
    State(state): State<Shared>,
    req: Request,
    next: axum::middleware::Next,
) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    match host {
        Some(h) if host_allowed(h, &state.allowed_hosts) => {
            state.monitor.count(next.run(req).await)
        }
        Some(h) => {
            let name = h.rsplit_once(':').map_or(h, |(n, _)| n).to_string();
            (
                StatusCode::MISDIRECTED_REQUEST,
                Json(json!({ "error": format!(
                    "this server does not answer to the name {name}; start it with --allow-host {name} to allow it"
                ) })),
            )
                .into_response()
        }
        None => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "the request names no host" })),
        )
            .into_response(),
    }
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

/// Limits on connections, so idle or slow clients cannot use up the
/// server's sockets.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Time a client has to send a request's headers, including the wait
    /// for the next request on a kept-alive connection.
    pub header_timeout: std::time::Duration,
    /// Time a request has until its response starts (a slowly sent body
    /// counts); a streamed body may then take as long as it needs.
    pub request_timeout: std::time::Duration,
    pub max_connections: usize,
    /// Per client address (IPv6: per /64).
    pub max_connections_per_address: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            header_timeout: std::time::Duration::from_secs(15),
            request_timeout: std::time::Duration::from_secs(60),
            max_connections: 512,
            max_connections_per_address: 32,
        }
    }
}

/// Listen on `addr` until `shutdown` resolves.
pub async fn serve(
    state: Shared,
    listener: tokio::net::TcpListener,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    serve_with(state, listener, shutdown, Limits::default()).await
}

/// Counts open connections in total and per address.
#[derive(Default)]
struct Connections {
    total: usize,
    by_address: HashMap<IpAddr, usize>,
}

struct ConnectionSlot {
    connections: Arc<std::sync::Mutex<Connections>>,
    address: IpAddr,
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        let mut c = self.connections.lock().unwrap_or_else(|e| e.into_inner());
        c.total -= 1;
        if let Some(n) = c.by_address.get_mut(&self.address) {
            *n -= 1;
            if *n == 0 {
                c.by_address.remove(&self.address);
            }
        }
    }
}

fn take_slot(
    connections: &Arc<std::sync::Mutex<Connections>>,
    peer: IpAddr,
    limits: &Limits,
) -> Option<ConnectionSlot> {
    let address = auth::address_key(peer);
    let mut c = connections.lock().unwrap_or_else(|e| e.into_inner());
    let mine = c.by_address.get(&address).copied().unwrap_or(0);
    if c.total >= limits.max_connections || mine >= limits.max_connections_per_address {
        return None;
    }
    c.total += 1;
    *c.by_address.entry(address).or_insert(0) += 1;
    Some(ConnectionSlot {
        connections: connections.clone(),
        address,
    })
}

/// [`serve`] with explicit connection limits.
pub async fn serve_with(
    state: Shared,
    listener: tokio::net::TcpListener,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
    limits: Limits,
) -> std::io::Result<()> {
    use hyper_util::rt::{TokioIo, TokioTimer};

    // Never derive a receiver URL from arbitrary Host or forwarding headers.
    let _ = state.listening.set(listener.local_addr()?);
    // End HLS sessions nobody fetches from any more.
    let reaper = {
        let state = state.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(15));
            loop {
                tick.tick().await;
                state.transcoder.reap(transcode::IDLE).await;
                state.delegations.reap();
                state.browsers.reap();
                state.rooms.reap();
            }
        })
    };
    let _stop_reaper = AbortOnDrop(reaper);
    let _backups = backups::Backups::schedule(&state);
    let app = router(state.clone()).layer(tower_http::timeout::TimeoutLayer::with_status_code(
        StatusCode::REQUEST_TIMEOUT,
        limits.request_timeout,
    ));
    let connections = Arc::new(std::sync::Mutex::new(Connections::default()));
    let graceful = hyper_util::server::graceful::GracefulShutdown::new();
    let mut http = hyper::server::conn::http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(limits.header_timeout);
    tokio::pin!(shutdown);
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(a) => a,
                Err(e) => {
                    // Out of file descriptors, most likely: wait for some
                    // connections to end.
                    tracing::warn!(error = %e, "cannot accept a connection");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let Some(slot) = take_slot(&connections, peer.ip(), &limits) else {
            // Closed straight away: too many connections.
            continue;
        };
        let app = app.clone();
        let service =
            hyper::service::service_fn(move |mut req: hyper::Request<hyper::body::Incoming>| {
                req.extensions_mut().insert(ConnectInfo(peer));
                app.clone().oneshot(req.map(Body::new))
            });
        let connection = graceful.watch(http.serve_connection(TokioIo::new(stream), service));
        tokio::spawn(async move {
            let _slot = slot;
            let _ = connection.await;
        });
    }
    tokio::select! {
        () = graceful.shutdown() => {}
        () = tokio::time::sleep(std::time::Duration::from_secs(10)) => {}
    }
    state.transcoder.close().await;
    Ok(())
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
    fn only_names_a_web_page_cannot_point_here() {
        let extra = vec!["media.example.org".to_string()];
        for ok in [
            "127.0.0.1:8686",
            "192.168.1.5",
            "[::1]:8686",
            "[fe80::1]",
            "localhost:8686",
            "nas",
            "NAS:8686",
            "nas.local",
            "kinora.home.arpa.",
            "box.lan:80",
            "media.example.org:8686",
        ] {
            assert!(host_allowed(ok, &extra), "{ok}");
        }
        for bad in [
            "evil.example.com",
            "evil.example.com:8686",
            "127.0.0.1.evil.com",
            "localhost.evil.com",
            "[not-an-ip]",
            "nas:port",
            "",
            ":8686",
        ] {
            assert!(!host_allowed(bad, &extra), "{bad}");
        }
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
