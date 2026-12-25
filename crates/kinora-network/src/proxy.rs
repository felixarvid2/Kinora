//! A small HTTP/1.1 server on `127.0.0.1` that serves files from network
//! sources to the player (mpv) and to ffprobe, with range requests so
//! seeking works. It binds to the loopback interface only, and every URL
//! carries a random token created at start-up, so other users and programs
//! on the machine cannot read shares through it. Each response closes its
//! connection; players open a new one for each seek.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::dav::{DavPool, DavReader};
use crate::{NetworkError, SmbPool};

/// An open file on either kind of share.
enum Reader {
    Smb(smb2::FileReader),
    Dav(DavReader),
}

impl Reader {
    fn size(&self) -> u64 {
        match self {
            Reader::Smb(r) => r.info().size,
            Reader::Dav(r) => r.size(),
        }
    }

    async fn read_at(&self, pos: u64, len: u64) -> crate::Result<Vec<u8>> {
        match self {
            Reader::Smb(r) => Ok(r.read_at(pos, len).await?),
            Reader::Dav(r) => r.read_at(pos, len).await,
        }
    }

    async fn close(self) {
        if let Reader::Smb(r) = self {
            let _ = r.close().await;
        }
    }
}

/// The shares the proxy serves from.
#[derive(Clone)]
pub struct Pools {
    pub smb: Arc<SmbPool>,
    pub dav: Arc<DavPool>,
}

/// Bytes read from the share per step while streaming a response.
const CHUNK: u64 = 1 << 20;
/// The largest request head accepted.
const MAX_HEAD: usize = 16 * 1024;

/// `n` random bytes as hex, from the operating system's generator.
pub fn random_hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).expect("the operating system's random generator works");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// One file a ticket opens, by ticket.
type Tickets = Arc<std::sync::Mutex<HashMap<String, (i64, String)>>>;

pub struct StreamProxy {
    addr: SocketAddr,
    token: String,
    tickets: Tickets,
}

/// A URL that opens one file through the proxy and stops working when the
/// ticket is dropped. For programs whose command line other users of the
/// computer can see (ffmpeg): such a URL gives at most that one file, and
/// only while it is in use, where a [`StreamProxy::url`] would open every
/// share.
pub struct Ticket {
    url: String,
    key: String,
    tickets: Tickets,
}

impl Ticket {
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.tickets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
    }
}

impl StreamProxy {
    /// Bind to a free port on 127.0.0.1 and serve until the runtime stops.
    pub async fn start(pool: Pools) -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let proxy = Arc::new(Self {
            addr: listener.local_addr()?,
            token: random_hex(16),
            tickets: Arc::default(),
        });
        let token = proxy.token.clone();
        let tickets = proxy.tickets.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = listener.accept().await else {
                    continue;
                };
                if !peer.ip().is_loopback() {
                    continue;
                }
                let pool = pool.clone();
                let token = token.clone();
                let tickets = tickets.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve(sock, &pool, &token, &tickets).await {
                        tracing::debug!(error = %e, "stream proxy request ended");
                    }
                });
            }
        });
        tracing::info!(
            port = proxy.addr.port(),
            "network stream proxy listening on 127.0.0.1"
        );
        Ok(proxy)
    }

    /// The URL the player opens for `relative` below source `source_id`.
    pub fn url(&self, source_id: i64, relative: &str) -> String {
        let path: Vec<String> = relative
            .split('/')
            .filter(|p| !p.is_empty())
            .map(percent_encode)
            .collect();
        format!(
            "http://{}/{}/{source_id}/{}",
            self.addr,
            self.token,
            path.join("/")
        )
    }

    /// A ticket for `relative` below source `source_id`; see [`Ticket`].
    pub fn ticket(&self, source_id: i64, relative: &str) -> Ticket {
        let key = random_hex(16);
        self.tickets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone(), (source_id, relative.to_string()));
        // The file name stays at the end, for programs that look at it.
        let name = relative.rsplit('/').next().unwrap_or("");
        Ticket {
            url: format!("http://{}/t/{key}/{}", self.addr, percent_encode(name)),
            key,
            tickets: self.tickets.clone(),
        }
    }

    /// Whether `url` is one of this proxy's URLs.
    pub fn owns(&self, url: &str) -> bool {
        url.starts_with(&format!("http://{}/{}/", self.addr, self.token))
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }
}

fn percent_encode(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A parsed `Range: bytes=…` header for a file of `size` bytes:
/// `Ok(Some((start, end_inclusive)))`, `Ok(None)` for the whole file, or
/// `Err(())` when the range cannot be satisfied.
pub(crate) fn parse_range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Only the first range of a multi-range request is served.
    let first = spec.split(',').next().unwrap_or("").trim();
    let (a, b) = first.split_once('-').ok_or(())?;
    let range = match (a.trim(), b.trim()) {
        ("", "") => return Err(()),
        ("", n) => {
            let n: u64 = n.parse().map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            (size.saturating_sub(n), size.saturating_sub(1))
        }
        (s, "") => (s.parse().map_err(|_| ())?, size.saturating_sub(1)),
        (s, e) => {
            let s: u64 = s.parse().map_err(|_| ())?;
            let e: u64 = e.parse().map_err(|_| ())?;
            (s, e.min(size.saturating_sub(1)))
        }
    };
    if size == 0 || range.0 >= size || range.0 > range.1 {
        return Err(());
    }
    Ok(Some(range))
}

pub(crate) fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mkv" | "mk3d" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "ts" | "m2ts" => "video/mp2t",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "srt" => "application/x-subrip",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

pub(crate) async fn respond_status(sock: &mut TcpStream, status: &str) -> std::io::Result<()> {
    sock.write_all(
        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .await
}

/// A request's method, target and `Range` header.
pub(crate) struct Head {
    pub method: String,
    pub target: String,
    pub range: Option<String>,
}

/// Read a request head; `None` when the client went away or sent too much
/// (already answered).
pub(crate) async fn read_head(sock: &mut TcpStream) -> std::io::Result<Option<Head>> {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut buf).await?;
        if n == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > MAX_HEAD {
            respond_status(sock, "431 Request Header Fields Too Large").await?;
            return Ok(None);
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = text.split("\r\n");
    let mut request = lines.next().unwrap_or("").split(' ');
    let (method, target) = (
        request.next().unwrap_or("").to_string(),
        request.next().unwrap_or("").to_string(),
    );
    let range = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.trim().to_string());
    Ok(Some(Head {
        method,
        target,
        range,
    }))
}

/// Compare secrets without an early exit.
pub(crate) fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

async fn serve(
    mut sock: TcpStream,
    pool: &Pools,
    token: &str,
    tickets: &Tickets,
) -> std::io::Result<()> {
    let Some(Head {
        method,
        target,
        range: range_header,
    }) = read_head(&mut sock).await?
    else {
        return Ok(());
    };
    let method = method.as_str();
    if method != "GET" && method != "HEAD" {
        return respond_status(&mut sock, "405 Method Not Allowed").await;
    }
    // /<token>/<source>/<path…>, or /t/<ticket>/<name>
    let path = target.split('?').next().unwrap_or("");
    let mut parts = path.trim_start_matches('/').splitn(3, '/');
    let (Some(t), Some(source), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return respond_status(&mut sock, "404 Not Found").await;
    };
    let (source, relative) = if t == "t" {
        let found = tickets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(k, _)| same_secret(k, source))
            .map(|(_, v)| v.clone());
        match found {
            Some(v) => v,
            None => return respond_status(&mut sock, "404 Not Found").await,
        }
    } else {
        let token_ok = same_secret(t, token);
        let (Ok(source), Some(relative)) = (source.parse::<i64>(), percent_decode(rest)) else {
            return respond_status(&mut sock, "404 Not Found").await;
        };
        if !token_ok {
            return respond_status(&mut sock, "404 Not Found").await;
        }
        (source, relative)
    };
    let opened = if pool.dav.is_registered(source) {
        pool.dav.reader(source, &relative).await.map(Reader::Dav)
    } else {
        pool.smb.reader(source, &relative).await.map(Reader::Smb)
    };
    let reader = match opened {
        Ok(r) => r,
        Err(NetworkError::NotFound(_) | NetworkError::InvalidAddress(_)) => {
            return respond_status(&mut sock, "404 Not Found").await;
        }
        Err(NetworkError::AccessDenied(_) | NetworkError::AuthFailed) => {
            return respond_status(&mut sock, "403 Forbidden").await;
        }
        Err(e) => {
            tracing::warn!(source, error = %e, "stream proxy could not open a file");
            return respond_status(&mut sock, "502 Bad Gateway").await;
        }
    };
    let size = reader.size();
    let (status, start, end) = match parse_range(range_header.as_deref(), size) {
        Ok(Some((s, e))) => ("206 Partial Content", s, e),
        Ok(None) => ("200 OK", 0, size.saturating_sub(1)),
        Err(()) => {
            sock.write_all(
                format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await?;
            return Ok(());
        }
    };
    let length = if size == 0 { 0 } else { end - start + 1 };
    let mut headers = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n",
        content_type(&relative)
    );
    if status.starts_with("206") {
        headers.push_str(&format!("Content-Range: bytes {start}-{end}/{size}\r\n"));
    }
    headers.push_str("\r\n");
    sock.write_all(headers.as_bytes()).await?;
    if method == "HEAD" || length == 0 {
        reader.close().await;
        return Ok(());
    }
    // Read the next chunk while the current one is written.
    let reader = Arc::new(reader);
    let mut pos = start;
    let read = |pos: u64| {
        let reader = reader.clone();
        let n = CHUNK.min(end + 1 - pos);
        tokio::spawn(async move { reader.read_at(pos, n).await })
    };
    let mut pending = Some(read(pos));
    while let Some(task) = pending.take() {
        let data = match task.await {
            Ok(Ok(d)) if !d.is_empty() => d,
            Ok(Err(e)) => {
                tracing::debug!(error = %e, "stream proxy read failed");
                break;
            }
            _ => break,
        };
        pos += data.len() as u64;
        if pos <= end {
            pending = Some(read(pos));
        }
        if sock.write_all(&data).await.is_err() {
            break;
        }
    }
    if let Ok(reader) = Arc::try_unwrap(reader) {
        reader.close().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=0-"), 100), Ok(Some((0, 99))));
        assert_eq!(parse_range(Some("bytes=10-19"), 100), Ok(Some((10, 19))));
        assert_eq!(parse_range(Some("bytes=90-200"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=-10"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=5-9, 20-30"), 100), Ok(Some((5, 9))));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=20-10"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=x-"), 100), Err(()));
        assert_eq!(parse_range(Some("items=0-1"), 100), Ok(None));
    }

    #[test]
    fn paths_round_trip() {
        let s = "Harbour Lights (2019)/Hä #1 ?.mkv";
        let encoded: Vec<String> = s.split('/').map(percent_encode).collect();
        assert_eq!(percent_decode(&encoded.join("/")).unwrap(), s);
        assert!(percent_decode("%zz").is_none());
    }
}
