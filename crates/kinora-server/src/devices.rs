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
// Only signal committed changes. No playback data or device identifiers
// cross this channel. Revision zero asks for an immediate snapshot.
#[derive(Default)]
pub(super) struct Changes(std::sync::Mutex<HashMap<i64, tokio::sync::watch::Sender<i64>>>);

impl Changes {
    fn notify(&self, user: i64) {
        if let Some(tx) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&user) {
            tx.send_modify(|rev| *rev += 1);
        }
    }
}

pub(super) async fn changes(
    State(state): State<Shared>,
    s: Session,
    UrlPath(revision): UrlPath<i64>,
) -> Json<i64> {
    let mut rx = state
        .changes
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(s.user.id)
        .or_insert_with(|| {
            let start = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            tokio::sync::watch::channel(start.max(1)).0
        })
        .subscribe();
    if *rx.borrow_and_update() == revision {
        let _ = tokio::time::timeout(Duration::from_secs(20), rx.changed()).await;
    }
    let current = *rx.borrow();
    Json(current)
}

pub(super) async fn profile(
    State(state): State<Shared>,
    s: Session,
    Json(batch): Json<kinora_db::ProfileBatch>,
) -> ApiResult<Json<kinora_db::ProfileReply>> {
    let (reply, changed) = s.db.exchange_profile_with_change(&batch).await?;
    if changed {
        state.changes.notify(s.user.id);
    }
    Ok(Json(reply))
}

pub(super) async fn exchange(
    State(state): State<Shared>,
    s: Session,
    Json(batch): Json<kinora_db::CatalogueBatch>,
) -> ApiResult<Json<Vec<CataloguePoint>>> {
    let (reply, changed) =
        s.db.exchange_profile_with_change(&kinora_db::ProfileBatch {
            progress: batch,
            extended: false,
            entries: vec![],
        })
        .await?;
    if changed {
        state.changes.notify(s.user.id);
    }
    let mut points = reply.points;
    kinora_db::legacy_points(&mut points);
    Ok(Json(points))
}

pub(super) async fn sync(
    State(state): State<Shared>,
    s: Session,
    Json(points): Json<Vec<CataloguePoint>>,
) -> ApiResult<Json<Vec<CataloguePoint>>> {
    if s.db.merge_catalogue(&points).await? > 0 {
        state.changes.notify(s.user.id);
    }
    let mut points = s.db.catalogue_points().await?;
    kinora_db::legacy_points(&mut points);
    Ok(Json(points))
}
