use super::{CONFIRM, IDLE, Key, Session, Stage, Status, random, token};
use axum::body::Body;
use hyper::{
    Method, Request, Response, StatusCode as Code, header::*, server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, task::JoinSet};

struct Routes {
    host: String,
    origin: String,
    session: Arc<Mutex<Session>>,
}

pub(super) fn neighbor(ip: Ipv4Addr, peer: Ipv4Addr, prefix: u8) -> bool {
    if cfg!(test) && ip.is_loopback() && peer.is_loopback() {
        return true;
    }
    peer.is_private()
        && peer != ip
        && (u32::from(ip) ^ u32::from(peer)).leading_zeros() >= prefix.into()
}

pub(super) async fn serve(
    listener: TcpListener,
    ip: Ipv4Addr,
    prefix: u8,
    host: String,
    session: Arc<Mutex<Session>>,
) {
    let routes = Arc::new(Routes {
        origin: format!("http://{host}"),
        host,
        session,
    });
    let mut connections = JoinSet::new();
    let mut expiry = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = expiry.tick() => {
                if !routes.session.lock().is_ok_and(|s| s.status(Instant::now()) != Status::Closed) {
                    break;
                }
            },
            socket = listener.accept() => {
                let Ok((socket, from)) = socket else { break };
                let IpAddr::V4(peer) = from.ip() else { continue };
                while connections.try_join_next().is_some() {}
                if !neighbor(ip, peer, prefix) || connections.len() >= 8 { continue; }
                let routes = routes.clone();
                connections.spawn(async move {
                    let service = service_fn(move |request| {
                        let response = routes.respond(request, peer);
                        async move { Ok::<_, Infallible>(response) }
                    });
                    let connection = http1::Builder::new().keep_alive(false).max_buf_size(8192)
                        .serve_connection(TokioIo::new(socket), service);
                    let _ = tokio::time::timeout(Duration::from_secs(5), connection).await;
                });
            }
        }
    }
}

fn reply(status: Code, mime: &'static str, text: impl Into<Body>) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .header(CACHE_CONTROL, "no-store")
        .header(REFERRER_POLICY, "no-referrer")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
        .body(text.into()).expect("static response headers")
}

fn empty(status: Code) -> Response<Body> {
    reply(status, "text/plain", Body::empty())
}

impl Routes {
    fn respond<B>(&self, request: Request<B>, peer: Ipv4Addr) -> Response<Body> {
        let headers = request.headers();
        let uri = request.uri();
        if headers.get(HOST).is_none_or(|v| v != self.host.as_str())
            || uri.authority().is_some()
            || uri.query().is_some()
        {
            return empty(Code::FORBIDDEN);
        }
        let path = uri.path();
        if request.method() == Method::GET {
            return match path {
                "/" => reply(
                    Code::OK,
                    "text/html; charset=utf-8",
                    include_str!("index.html"),
                ),
                "/remote.css" => reply(Code::OK, "text/css", include_str!("remote.css")),
                "/remote.js" => reply(
                    Code::OK,
                    "text/javascript; charset=utf-8",
                    include_str!("remote.js"),
                ),
                _ => empty(Code::NOT_FOUND),
            };
        }
        if request.method() != Method::POST
            || headers
                .get(ORIGIN)
                .is_none_or(|v| v != self.origin.as_str())
            || headers.contains_key(TRANSFER_ENCODING)
            || headers.get(CONTENT_LENGTH).is_some_and(|v| v != "0")
        {
            return empty(Code::FORBIDDEN);
        }
        let token_received = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "));
        let Ok(mut session) = self.session.lock() else {
            return empty(Code::GONE);
        };
        let now = Instant::now();
        if session.status(now) == Status::Closed {
            return empty(Code::GONE);
        }
        if token_received != Some(&session.token) || session.peer.is_some_and(|bound| peer != bound)
        {
            return empty(Code::FORBIDDEN);
        }
        match (path, session.status(now)) {
            ("/pair", Status::Scanning { .. }) => {
                // Invalidate the QR before showing a matching number. The
                // unrelated session credential belongs to one phone only.
                let (Ok(ticket), Ok(bytes)) = (token(), random()) else {
                    return empty(Code::SERVICE_UNAVAILABLE);
                };
                let code = 100_000 + u32::from_le_bytes(bytes) % 900_000;
                session.stage = Stage::Pending(code);
                session.peer = Some(peer);
                session.token = ticket.clone();
                session.deadline = now + CONFIRM;
                reply(
                    Code::OK,
                    "application/json",
                    serde_json::json!({"code": code, "token": ticket}).to_string(),
                )
            }
            ("/disconnect", Status::Connected | Status::Pending { .. }) => {
                session.stage = Stage::Closed;
                empty(Code::NO_CONTENT)
            }
            ("/status", Status::Pending { .. }) => empty(Code::ACCEPTED),
            ("/status", Status::Connected) => empty(Code::NO_CONTENT),
            (path, Status::Connected) if path.starts_with("/key/") => {
                let Some(key) = Key::parse(&path[5..]) else {
                    return empty(Code::NOT_FOUND);
                };
                if session
                    .last_key
                    .is_some_and(|last| now.duration_since(last) < Duration::from_millis(55))
                    || session.sender.try_send(key).is_err()
                {
                    return empty(Code::TOO_MANY_REQUESTS);
                }
                session.last_key = Some(now);
                session.deadline = now + IDLE;
                empty(Code::NO_CONTENT)
            }
            _ => empty(Code::FORBIDDEN),
        }
    }
}
