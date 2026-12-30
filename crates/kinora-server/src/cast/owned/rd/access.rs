//! Server authorisation is separate from the phone and from a Cast request.
//! A permit lives only in this process and expires with its issuing sign-in.
//! Playback keeps a weak reference so reauthorising never revives old casts.
use super::*;
use kinora_network::debrid::Debrid;
use std::sync::{
    Weak,
    atomic::{AtomicBool, Ordering},
};

const LIFETIME: Duration = Duration::from_secs(4 * 60 * 60);

#[derive(Default)]
pub(crate) struct Grants(Mutex<HashMap<i64, Arc<Permit>>>);

pub(super) struct Permit {
    pub(super) api: Debrid,
    issuer: Vec<u8>,
    db: Database,
    expires: Instant,
    revoked: AtomicBool,
    renew: bool,
    next: bool,
}

impl Permit {
    pub(super) async fn check(&self, renew: bool, next: bool) -> bool {
        (!renew || self.renew)
            && (!next || self.next)
            && self.active()
            && self
                .db
                .session_user(&self.issuer)
                .await
                .is_ok_and(|u| u.is_some())
            && self.active()
    }
    pub(super) fn active(&self) -> bool {
        self.expires > Instant::now() && !self.revoked.load(Ordering::Acquire)
    }
    fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }
}

impl Grants {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Arc<Permit>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn reap(&self) {
        self.lock().retain(|_, permit| permit.active());
    }
    pub(crate) fn sign_out(&self, token: &[u8]) {
        self.lock().retain(|_, p| {
            if p.issuer == token {
                p.revoke();
                return false;
            }
            p.active()
        });
    }
    pub(crate) fn clear(&self, user: i64) {
        if let Some(old) = self.lock().remove(&user) {
            old.revoke();
        }
    }
    fn insert(&self, s: &Session, options: &Setup, api: Debrid) -> ApiResult<()> {
        self.reap();
        let mut grants = self.lock();
        if grants.len() >= 128 && !grants.contains_key(&s.user.id) {
            return Err(ApiError::Busy("Too many active permissions".into()));
        }
        let grant = Arc::new(Permit {
            api,
            issuer: s.token_hash.clone(),
            db: s.db.clone(),
            expires: Instant::now() + LIFETIME,
            revoked: AtomicBool::new(false),
            renew: options.renew,
            next: options.next,
        });
        if let Some(old) = grants.insert(s.user.id, grant) {
            old.revoke();
        }
        Ok(())
    }
    pub(super) async fn access(
        &self,
        s: &Session,
        renew: bool,
        next: bool,
    ) -> ApiResult<Weak<Permit>> {
        let p = self.lock().get(&s.user.id).cloned();
        if let Some(p) = p
            && p.check(renew, next).await
        {
            return Ok(Arc::downgrade(&p));
        }
        Err(ApiError::Forbidden(
            "Enable the requested permissions on your Kinora Server first",
        ))
    }

    pub(crate) async fn capabilities(&self, s: &Session) -> serde_json::Value {
        let p = self.lock().get(&s.user.id).cloned();
        if let Some(p) = p
            && p.check(false, false).await
        {
            return json!({"renew":p.renew,"next":p.next,"seconds":p.expires.saturating_duration_since(Instant::now()).as_secs()});
        }
        json!({"renew":false,"next":false,"seconds":0})
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Setup {
    token: String,
    renew: bool,
    next: bool,
}

fn secure(peer: SocketAddr, headers: &axum::http::HeaderMap) -> bool {
    if !peer.ip().to_canonical().is_loopback() {
        return false;
    }
    if let Some(proto) = headers.get("x-forwarded-proto") {
        return proto == "https";
    }
    // Unproxied, same-origin loopback page, also valid offline.
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let local = host
        .parse::<axum::http::uri::Authority>()
        .is_ok_and(|a| matches!(a.host(), "127.0.0.1" | "[::1]" | "localhost"));
    local && origin == format!("http://{host}")
}

pub(crate) async fn configure(
    State(state): State<Shared>,
    s: Session,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    Json(req): Json<Setup>,
) -> ApiResult<StatusCode> {
    if !secure(peer, &headers) {
        return Err(ApiError::Forbidden(
            "Use the local console or the trusted HTTPS proxy",
        ));
    }
    if !req.renew && !req.next {
        return Err(ApiError::Invalid("Choose a permission".into()));
    }
    let api = Debrid::new(&req.token)
        .map_err(|_| ApiError::Invalid("Invalid Real-Debrid token".into()))?;
    // Authorisation must work and the sign-in must still exist when the provider responds.
    api.verify()
        .await
        .map_err(|_| ApiError::Invalid("Real-Debrid could not verify this account".into()))?;
    if state.db.session_user(&s.token_hash).await?.is_none() {
        return Err(ApiError::Unauthorized);
    }
    state.delegations.insert(&s, &req, api)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn permissions(
    State(state): State<Shared>,
    s: Session,
) -> Json<serde_json::Value> {
    Json(state.delegations.capabilities(&s).await)
}

pub(crate) async fn revoke(State(state): State<Shared>, s: Session) -> StatusCode {
    state.delegations.clear(s.user.id);
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_local_browser_or_same_host_https_proxy_can_supply_a_credential() {
        let mut h = axum::http::HeaderMap::new();
        let peer = "127.0.0.1:4567".parse().unwrap();
        h.insert(header::HOST, "127.0.0.1:8686".parse().unwrap());
        assert!(!secure(peer, &h));
        h.insert(header::ORIGIN, "http://127.0.0.1:8686".parse().unwrap());
        assert!(secure(peer, &h));
        h.insert("x-forwarded-proto", "http".parse().unwrap());
        assert!(!secure(peer, &h));
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(secure(peer, &h));
        assert!(!secure("192.168.0.5:2000".parse().unwrap(), &h));
    }

    #[tokio::test]
    async fn only_selected_scopes_and_revocation_survive_a_viewer_reconnect() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("test.db")).await.unwrap();
        let user = db.create_user("test", "fake", false).await.unwrap();
        let id = user.id;
        let other = db.create_user("other", "fake", false).await.unwrap();
        let token_hash = vec![7u8; 32];
        db.create_session(id, &token_hash, None, 3600)
            .await
            .unwrap();
        let s = Session {
            user,
            db: db.for_user(id),
            token_hash,
        };
        let second = Session {
            user: other.clone(),
            db: db.for_user(other.id),
            token_hash: vec![8u8; 32],
        };
        let grants = Grants::default();
        let req = Setup {
            token: "test".into(),
            renew: true,
            next: false,
        };
        let grant = || {
            grants
                .insert(&s, &req, Debrid::new("test").unwrap())
                .unwrap()
        };
        grant();
        let current = grants
            .access(&s, true, false)
            .await
            .unwrap()
            .upgrade()
            .unwrap();
        assert!(grants.access(&s, false, true).await.is_err());
        assert!(grants.access(&second, true, false).await.is_err());
        grant();
        assert!(!current.check(true, false).await);
        let replacement = grants
            .access(&s, true, false)
            .await
            .unwrap()
            .upgrade()
            .unwrap();
        grants.clear(id);
        assert!(!replacement.check(true, false).await);
        grant();
        db.delete_session(&s.token_hash).await.unwrap();
        assert!(grants.access(&s, true, false).await.is_err());
        assert_eq!(grants.capabilities(&s).await["seconds"], 0);
    }
}
