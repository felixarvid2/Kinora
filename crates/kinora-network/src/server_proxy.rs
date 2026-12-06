//! A loopback HTTP server through which the player streams from a Kinora
//! server, so the player never holds the server's token.
//!
//! Handing mpv an `Authorization` header is not safe: FFmpeg sends it on
//! every request it makes for that file, including redirect targets, HLS
//! segment URLs and the entries of a playlist file, so a file in a server
//! library that is really a playlist pointing elsewhere would send the
//! token to another host. Here the player opens `http://127.0.0.1:PORT/
//! <secret>/<server>/…`; the proxy adds the token itself, only for the
//! server's own stream and HLS paths, never follows redirects, and passes
//! nothing else on. Like [`crate::StreamProxy`] it listens on loopback only,
//! and its URLs carry a random secret so other users of the computer cannot
//! use it.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

use crate::ServerClient;
use crate::proxy::{Head, random_hex, read_head, respond_status, same_secret};

/// A server's address and token.
#[derive(Clone)]
struct Access {
    base: String,
    token: String,
}

pub struct ServerProxy {
    addr: SocketAddr,
    secret: String,
    servers: Arc<Mutex<HashMap<i64, Access>>>,
}

/// The server path a proxy path below `/<secret>/<server>/` stands for:
/// `items/<id>` is the item's stream, `hls/<session>/<file>` a file of an
/// HLS session. Anything else is refused.
pub fn upstream_path(rest: &str) -> Option<String> {
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        ["items", id]
            if !id.is_empty() && id.len() <= 18 && id.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(format!("/api/items/{id}/stream"))
        }
        ["hls", session, file]
            if !session.is_empty()
                && session.len() <= 64
                && session.bytes().all(|b| b.is_ascii_alphanumeric())
                && hls_file(file) =>
        {
            Some(format!("/api/transcode/{session}/{file}"))
        }
        _ => None,
    }
}

fn hls_file(name: &str) -> bool {
    name == "index.m3u8"
        || name
            .strip_prefix("seg")
            .and_then(|n| n.strip_suffix(".ts"))
            .is_some_and(|n| !n.is_empty() && n.len() <= 8 && n.bytes().all(|b| b.is_ascii_digit()))
}

impl ServerProxy {
    /// Bind to a free port on 127.0.0.1 and serve until the runtime stops.
    pub async fn start(client: ServerClient) -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let proxy = Arc::new(Self {
            addr: listener.local_addr()?,
            secret: random_hex(16),
            servers: Arc::default(),
        });
        let secret = proxy.secret.clone();
        let servers = proxy.servers.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = listener.accept().await else {
                    continue;
                };
                if !peer.ip().is_loopback() {
                    continue;
                }
                let client = client.clone();
                let secret = secret.clone();
                let servers = servers.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve(sock, &client, &secret, &servers).await {
                        tracing::debug!(error = %e, "server proxy request ended");
                    }
                });
            }
        });
        tracing::info!(
            port = proxy.addr.port(),
            "server stream proxy listening on 127.0.0.1"
        );
        Ok(proxy)
    }

    /// Stream from server `id` at `base` with `token` (replacing what was
    /// registered for it).
    pub fn register(&self, id: i64, base: &str, token: &str) {
        self.lock().insert(
            id,
            Access {
                base: base.trim_end_matches('/').to_string(),
                token: token.to_string(),
            },
        );
    }

    pub fn forget(&self, id: i64) {
        self.lock().remove(&id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Access>> {
        self.servers.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn prefix(&self, server: i64) -> String {
        format!("http://{}/{}/{server}", self.addr, self.secret)
    }

    /// The URL the player opens for an item's stream.
    pub fn item_url(&self, server: i64, item: i64) -> String {
        format!("{}/items/{item}", self.prefix(server))
    }

    /// The URL the player opens for an HLS session's playlist.
    pub fn hls_url(&self, server: i64, session: &str) -> String {
        format!("{}/hls/{session}/index.m3u8", self.prefix(server))
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }
}

async fn serve(
    mut sock: TcpStream,
    client: &ServerClient,
    secret: &str,
    servers: &Mutex<HashMap<i64, Access>>,
) -> std::io::Result<()> {
    let Some(Head {
        method,
        target,
        range,
    }) = read_head(&mut sock).await?
    else {
        return Ok(());
    };
    if method != "GET" && method != "HEAD" {
        return respond_status(&mut sock, "405 Method Not Allowed").await;
    }
    // /<secret>/<server>/<rest>
    let path = target.split('?').next().unwrap_or("");
    let mut parts = path.trim_start_matches('/').splitn(3, '/');
    let (Some(s), Some(server), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return respond_status(&mut sock, "404 Not Found").await;
    };
    if !same_secret(s, secret) {
        return respond_status(&mut sock, "404 Not Found").await;
    }
    let (Ok(server), Some(upstream)) = (server.parse::<i64>(), upstream_path(rest)) else {
        return respond_status(&mut sock, "404 Not Found").await;
    };
    let Some(access) = servers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&server)
        .cloned()
    else {
        return respond_status(&mut sock, "404 Not Found").await;
    };
    let mut answer = match client
        .fetch(&access.base, &access.token, &upstream, range.as_deref())
        .await
    {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!(server, error = %e, "the server could not be reached");
            return respond_status(&mut sock, "502 Bad Gateway").await;
        }
    };
    let status = answer.status().as_u16();
    let line = match status {
        200 => "200 OK",
        206 => "206 Partial Content",
        416 => "416 Range Not Satisfiable",
        401 | 403 => return respond_status(&mut sock, "403 Forbidden").await,
        404 => return respond_status(&mut sock, "404 Not Found").await,
        // Redirects included: the token is never sent anywhere else, and
        // the player is not told where to go instead.
        _ => {
            tracing::warn!(server, status, "the server refused a stream");
            return respond_status(&mut sock, "502 Bad Gateway").await;
        }
    };
    let mut headers =
        format!("HTTP/1.1 {line}\r\nCache-Control: no-store\r\nConnection: close\r\n");
    for name in [
        reqwest::header::CONTENT_TYPE,
        reqwest::header::CONTENT_LENGTH,
        reqwest::header::CONTENT_RANGE,
        reqwest::header::ACCEPT_RANGES,
    ] {
        if let Some(v) = answer.headers().get(&name).and_then(|v| v.to_str().ok())
            && !v.contains(['\r', '\n'])
        {
            headers.push_str(&format!("{name}: {v}\r\n"));
        }
    }
    headers.push_str("\r\n");
    sock.write_all(headers.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(());
    }
    while let Ok(Some(chunk)) = answer.chunk().await {
        if sock.write_all(&chunk).await.is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_stream_and_hls_paths_are_passed_on() {
        assert_eq!(
            upstream_path("items/42").as_deref(),
            Some("/api/items/42/stream")
        );
        assert_eq!(
            upstream_path("hls/ab12cd/index.m3u8").as_deref(),
            Some("/api/transcode/ab12cd/index.m3u8")
        );
        assert_eq!(
            upstream_path("hls/ab12cd/seg00007.ts").as_deref(),
            Some("/api/transcode/ab12cd/seg00007.ts")
        );
        for bad in [
            "items/",
            "items/4x",
            "items/42/stream",
            "items/..%2F",
            "hls/ab12cd/ffmpeg.log",
            "hls/../index.m3u8",
            "hls/a.b/index.m3u8",
            "hls/ab12cd/seg.ts",
            "users",
            "",
        ] {
            assert_eq!(upstream_path(bad), None, "{bad}");
        }
    }
}
