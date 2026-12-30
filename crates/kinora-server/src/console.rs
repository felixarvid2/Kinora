//! Same-origin web client. All operator actions use the same bearer and
//! administrator checks as the native client. Static assets have no secrets.
use super::*;
pub(crate) mod metrics;

pub(super) async fn index() -> Response {
    let mut reply = axum::response::Html(include_str!("../web/index.html")).into_response();
    reply.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    ));
    reply
}

pub(super) async fn file(UrlPath(name): UrlPath<String>) -> ApiResult<Response> {
    let (kind, body) = match name.as_str() {
        "kinora.svg" => (
            "image/svg+xml",
            include_str!("../../../cast-receiver/kinora.svg"),
        ),
        "app.css" => ("text/css; charset=utf-8", include_str!("../web/app.css")),
        "library.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/library.js"),
        ),
        "player.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/player.js"),
        ),
        "captions.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/captions.js"),
        ),
        "rooms.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/rooms.js"),
        ),
        "hls.light.min.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/vendor/hls.light.min.js"),
        ),
        "hls.LICENSE.txt" => (
            "text/plain; charset=utf-8",
            include_str!("../web/vendor/hls.LICENSE.txt"),
        ),
        "app.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/app.js"),
        ),
        "admin.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/admin.js"),
        ),
        "access.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../web/access.js"),
        ),
        _ => return Err(ApiError::NotFound("asset unavailable".into())),
    };
    Ok(([(header::CONTENT_TYPE, kind)], body).into_response())
}

pub(super) async fn status(
    State(state): State<Shared>,
    Admin(s): Admin,
) -> ApiResult<Json<serde_json::Value>> {
    let monitor = state.clone();
    let metrics = blocking(move || monitor.monitor.read()).await?;
    let devices = state.db.active_sign_ins(&s.token_hash).await?;
    let backups = state.backups.info().await;
    Ok(Json(json!({
        "version":env!("CARGO_PKG_VERSION"),"devices": devices, "metrics":metrics,
        "transcodes":state.transcoder.sessions().len(),
        "casts":state.tv.overview(), "encoder":state.transcoder.encoder().codec(),
        "backups": backups
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Role {
    is_admin: bool,
}

pub(super) async fn change_role(
    State(state): State<Shared>,
    Admin(s): Admin,
    UrlPath(id): UrlPath<i64>,
    Json(role): Json<Role>,
) -> ApiResult<Json<User>> {
    let user = state
        .db
        .change_role(&s.token_hash, id, role.is_admin)
        .await?;
    state.delegations.clear(id);
    state.lock_playing().retain(|_, entry| entry.user_id != id);
    Ok(Json(user))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct SignIn {
    user_id: i64,
    created_at: i64,
}

pub(super) async fn revoke(
    State(state): State<Shared>,
    Admin(s): Admin,
    UrlPath(id): UrlPath<i64>,
    Query(query): Query<SignIn>,
) -> ApiResult<StatusCode> {
    let key = state
        .db
        .end_sign_in(id, query.user_id, query.created_at, &s.token_hash)
        .await?;
    state.lock_playing().remove(&key);
    state.delegations.sign_out(&key);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn end_cast(
    State(state): State<Shared>,
    _: Admin,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<StatusCode> {
    if !state.tv.stop(&id) {
        return Err(ApiError::NotFound("Cast session unavailable".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn backup(State(state): State<Shared>, _: Admin) -> ApiResult<StatusCode> {
    backups::Backups::start(&state)?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Test {
    encoder: String,
    apply: bool,
}

pub(super) async fn encoder(
    State(state): State<Shared>,
    _: Admin,
    Json(request): Json<Test>,
) -> ApiResult<Json<serde_json::Value>> {
    use hwenc::Encoder;
    // The operator may have selected a particular DRI render device. Never
    // take device paths or raw FFmpeg arguments from the browser.
    let encoder = match request.encoder.as_str() {
        "qsv" => Encoder::Qsv,
        "nvenc" => Encoder::Nvenc,
        "vaapi" => Encoder::Vaapi(state.vaapi.clone()),
        "cpu" => Encoder::Software,
        _ => return Err(ApiError::Invalid("unknown encoder".into())),
    };
    let _guard = state
        .check_encoder
        .try_lock()
        .map_err(|_| ApiError::Busy("an encoding check is already running".into()))?;
    let available = hwenc::trial(state.transcoder.ffmpeg(), &encoder)
        .await
        .is_ok();
    if available && request.apply {
        state.transcoder.set_encoder(encoder.clone());
    }
    Ok(Json(
        json!({"tested":encoder.codec(),"available":available,"active":state.transcoder.encoder().codec()}),
    ))
}
