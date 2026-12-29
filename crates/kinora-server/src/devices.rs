use super::*;
use kinora_db::CataloguePoint;
use std::time::{Duration, Instant};

/// Only a hash of the single-use invitation is held, bound to the session
/// that issued it. Closing the server also invalidates all invitations.
#[derive(Default)]
pub(super) struct Invitations(std::sync::Mutex<HashMap<Vec<u8>, Invite>>);
struct Invite {
    issuer: Vec<u8>,
    expires: Instant,
}

pub(super) async fn invite(
    State(state): State<Shared>,
    s: Session,
) -> ApiResult<Json<serde_json::Value>> {
    let code = auth::new_token()[..20].to_owned();
    let mut pending = state
        .invitations
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    pending.retain(|_, v| v.expires > Instant::now() && v.issuer != s.token_hash);
    if pending.len() >= 256 {
        return Err(ApiError::Busy("too many pending invitations".into()));
    }
    pending.insert(
        auth::token_hash(&code),
        Invite {
            issuer: s.token_hash,
            expires: Instant::now() + Duration::from_secs(120),
        },
    );
    Ok(Json(json!({"code":code})))
}
pub(super) async fn cancel(State(state): State<Shared>, s: Session) -> StatusCode {
    state
        .invitations
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, v| v.issuer != s.token_hash);
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
pub(super) struct Exchange {
    code: String,
}
pub(super) async fn redeem(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Exchange>,
) -> ApiResult<Json<LoginReply>> {
    let attempt = state
        .throttle
        .begin(peer.ip(), "device pairing")
        .map_err(refused)?;
    let invite = state
        .invitations
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&auth::token_hash(&body.code));
    let Some(invite) = invite.filter(|i| i.expires > Instant::now()) else {
        attempt.failed();
        return Err(ApiError::BadCredentials);
    };
    let user = state
        .db
        .session_user(&invite.issuer)
        .await?
        .ok_or(ApiError::BadCredentials)?;
    let token = auth::new_token();
    state
        .db
        .create_session(
            user.id,
            &auth::token_hash(&token),
            Some("Kinora paired device"),
            auth::SESSION_SECS,
        )
        .await?;
    attempt.succeeded();
    Ok(Json(LoginReply {
        token,
        user,
        expires_in: auth::SESSION_SECS,
    }))
}
pub(super) async fn list(s: Session) -> ApiResult<Json<Vec<(i64, String, i64)>>> {
    Ok(Json(s.db.devices(&s.token_hash).await?))
}
pub(super) async fn revoke(s: Session, UrlPath(id): UrlPath<i64>) -> ApiResult<StatusCode> {
    s.db.revoke_device(id, &s.token_hash).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn profile(
    s: Session,
    Json(batch): Json<kinora_db::ProfileBatch>,
) -> ApiResult<Json<kinora_db::ProfileReply>> {
    Ok(Json(s.db.exchange_profile(&batch).await?))
}

pub(super) async fn exchange(
    s: Session,
    Json(batch): Json<kinora_db::CatalogueBatch>,
) -> ApiResult<Json<Vec<CataloguePoint>>> {
    let mut points = s.db.exchange_catalogue(&batch).await?;
    kinora_db::legacy_points(&mut points);
    Ok(Json(points))
}

pub(super) async fn sync(
    s: Session,
    Json(points): Json<Vec<CataloguePoint>>,
) -> ApiResult<Json<Vec<CataloguePoint>>> {
    s.db.merge_catalogue(&points).await?;
    let mut points = s.db.catalogue_points().await?;
    kinora_db::legacy_points(&mut points);
    Ok(Json(points))
}
