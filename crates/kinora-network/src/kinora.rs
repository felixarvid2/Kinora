//! A client for Kinora's own media server (`kinora-server`): sign in, read
//! JSON, download images. The token is passed in by the caller (the app
//! keeps it in the keychain) and sent only in the `Authorization` header,
//! only to the server it came from: redirects are not followed.

use std::path::Path;
use std::time::Duration;

use reqwest::{Method, StatusCode, Url};
use serde_json::{Value, json};

use crate::{NetworkError, Result};

/// The largest JSON answer read.
const MAX_JSON: usize = 32 << 20;
/// The largest image downloaded.
const MAX_IMAGE: usize = 20 << 20;
/// The most JSON values (object members and array items) kept from one
/// answer. A page holds at most 500 items, each a few dozen fields, so a
/// real answer is far below this; a server that answers with millions is
/// refused.
const MAX_VALUES: usize = 500_000;
/// The longest string or object key kept from one answer, in bytes.
const MAX_STRING: usize = 1 << 20;
/// The deepest nesting kept from one answer.
const MAX_DEPTH: usize = 32;
/// The most characters of a server's error text shown in an error.
const MAX_MESSAGE_CHARS: usize = 200;
/// The most characters kept of an account name from a sign-in answer (the
/// server allows 64).
const MAX_NAME_CHARS: usize = 64;

/// `http(s)://host[:port]` from what a user typed (a trailing slash or
/// `/api/...` path is dropped; credentials in the address are refused).
pub fn normalize_url(input: &str) -> Result<String> {
    let input = input.trim();
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("http://{input}")
    };
    let url = Url::parse(&with_scheme)
        .map_err(|e| NetworkError::InvalidAddress(format!("{input}: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(NetworkError::InvalidAddress(format!(
            "{input}: expected http:// or https://"
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(NetworkError::InvalidAddress(
            "put the user name in its own field, not in the address".into(),
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| NetworkError::InvalidAddress(format!("{input}: no server name")))?;
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    Ok(match url.port() {
        Some(p) => format!("{}://{host}:{p}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

/// A signed-in account.
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub token: String,
    pub user_name: String,
    pub is_admin: bool,
}

#[derive(Clone)]
pub struct ServerClient {
    http: reqwest::Client,
    /// For files: no limit on the whole transfer, only on silence.
    long: reqwest::Client,
}

/// A file being fetched from the server.
#[derive(Debug)]
pub struct Transfer {
    pub response: reqwest::Response,
    /// The whole file's size, when the server says.
    pub total: Option<u64>,
    /// Whether the answer continues from the requested offset (`false`
    /// means it starts at byte 0).
    pub resumed: bool,
    /// How many body bytes the answer's `Content-Range` names, when it
    /// says: a body of another length is a failed download.
    pub expected: Option<u64>,
}

/// The first and last byte a `Content-Range` header names, and the whole
/// file's size when the server gives one (`None` for `*`). Anything else
/// is refused: the answer is untrusted input.
fn content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.rsplit_once('/')?;
    let total = match total.trim() {
        "*" => None,
        n => Some(n.trim().parse::<u64>().ok()?),
    };
    let (start, end) = range.split_once('-')?;
    let start = start.trim().parse::<u64>().ok()?;
    let end = end.trim().parse::<u64>().ok()?;
    // The range must hold at least one byte, and its end must be inside
    // the file the server names.
    end.checked_sub(start)?.checked_add(1)?;
    if total.is_some_and(|t| end >= t) {
        return None;
    }
    Some((start, end, total))
}

impl Default for ServerClient {
    fn default() -> Self {
        Self::new()
    }
}

fn unreachable(e: reqwest::Error) -> NetworkError {
    NetworkError::Unreachable(e.without_url().to_string())
}

fn too_large() -> NetworkError {
    NetworkError::Unreachable("the server's answer is too large".into())
}

async fn read_limited(mut r: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    if r.content_length().is_some_and(|l| l as usize > limit) {
        return Err(too_large());
    }
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(unreachable)? {
        out.extend_from_slice(&chunk);
        if out.len() > limit {
            return Err(too_large());
        }
    }
    Ok(out)
}

/// Whether an answer is small enough to keep: at most [`MAX_VALUES`]
/// values, no string or key longer than [`MAX_STRING`] bytes, and nesting
/// no deeper than [`MAX_DEPTH`]. The depth guard bounds the recursion, so
/// a hostile answer cannot overflow the call stack.
fn bounded(value: &Value, depth: usize, values: &mut usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    *values += 1;
    if *values > MAX_VALUES {
        return false;
    }
    match value {
        Value::String(s) if s.len() > MAX_STRING => false,
        Value::Array(items) => items.iter().all(|v| bounded(v, depth + 1, values)),
        Value::Object(members) => members
            .iter()
            .all(|(key, v)| key.len() <= MAX_STRING && bounded(v, depth + 1, values)),
        _ => true,
    }
}

/// A server's error text as one short line: control characters become
/// spaces and at most [`MAX_MESSAGE_CHARS`] characters are kept, so a
/// server cannot fill the error shown to the user.
fn one_line(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.trim().chars();
    for _ in 0..MAX_MESSAGE_CHARS {
        let Some(c) = chars.next() else { break };
        out.push(if c.is_control() { ' ' } else { c });
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out.trim_end().to_string()
}

/// The `error` field of a parsed error answer, if it names one.
fn error_message(value: &Value) -> Option<String> {
    let message = one_line(value["error"].as_str()?);
    (!message.is_empty()).then_some(message)
}

/// Turn an error answer into an error, with the server's message.
async fn check(r: reqwest::Response) -> Result<reqwest::Response> {
    let status = r.status();
    if status.is_success() {
        return Ok(r);
    }
    let message = read_limited(r, 64 * 1024)
        .await
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| error_message(&v))
        .unwrap_or_else(|| status.to_string());
    Err(match status {
        StatusCode::UNAUTHORIZED => NetworkError::AuthFailed,
        StatusCode::FORBIDDEN => NetworkError::AccessDenied(message),
        StatusCode::NOT_FOUND => NetworkError::NotFound(message),
        _ => NetworkError::Unreachable(format!("the server answered: {message}")),
    })
}

impl ServerClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("the HTTP client can be built");
        let long = reqwest::Client::builder()
            .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("the HTTP client can be built");
        Self { http, long }
    }

    /// Start fetching `path` from byte `from` (0 for the whole file).
    pub async fn transfer(
        &self,
        base: &str,
        token: &str,
        path: &str,
        from: u64,
    ) -> Result<Transfer> {
        let mut req = self.long.get(Self::url(base, path)).bearer_auth(token);
        if from > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        let response = check(req.send().await.map_err(unreachable)?).await?;
        Self::checked_transfer(response, from)
    }

    /// Download a media file without Kinora credentials. Only the torrent
    /// engines on loopback use plain HTTP, and cannot redirect the request.
    pub async fn stream_transfer(url: &str, from: u64, torrent: bool) -> Result<Transfer> {
        let invalid = || NetworkError::Unreachable("expected a downloadable video file".into());
        let url = Url::parse(url).map_err(|_| invalid())?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid());
        }
        let builder = reqwest::Client::builder()
            .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(90))
            .referer(false);
        let builder = match url.scheme() {
            "https" => builder
                .https_only(true)
                .redirect(reqwest::redirect::Policy::limited(8)),
            "http"
                if torrent
                    && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
                    && (url.path().starts_with("/t/") || url.path().starts_with("/torrent/")) =>
            {
                builder
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
            }
            _ => return Err(invalid()),
        };
        let mut req = builder
            .build()
            .map_err(unreachable)?
            .get(url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if from > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={from}-"));
        }
        let response = req.send().await.map_err(unreachable)?;
        if !matches!(
            response.status(),
            StatusCode::OK | StatusCode::PARTIAL_CONTENT
        ) {
            return Err(NetworkError::Unreachable(format!(
                "download failed ({})",
                response.status()
            )));
        }
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let path = response.url().path().to_ascii_lowercase();
        if mime.starts_with("text/")
            || mime.contains("mpegurl")
            || mime.contains("json")
            || mime.contains("xml")
            || mime.contains("bittorrent")
            || mime.starts_with("image/")
            || [".m3u8", ".mpd", ".torrent"]
                .iter()
                .any(|suffix| path.ends_with(suffix))
        {
            return Err(invalid());
        }
        let transfer = Self::checked_transfer(response, from)?;
        if transfer.total == Some(0) || (transfer.resumed && transfer.total.is_none()) {
            return Err(invalid());
        }
        Ok(transfer)
    }

    fn checked_transfer(response: reqwest::Response, from: u64) -> Result<Transfer> {
        let resumed = response.status() == StatusCode::PARTIAL_CONTENT;
        let range = if resumed {
            response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(content_range)
        } else {
            None
        };
        if resumed {
            // Appending an answer that starts somewhere else than the
            // byte asked for would corrupt the copy.
            let Some((start, _, _)) = range else {
                return Err(NetworkError::Unreachable(
                    "the server sent part of the file without saying which part".into(),
                ));
            };
            if start != from {
                return Err(NetworkError::Unreachable(format!(
                    "the server sent the file from byte {start} instead of byte {from}"
                )));
            }
        }
        let (total, expected) = match range {
            Some((start, end, total)) => (total, Some(end - start + 1)),
            None => (response.content_length(), None),
        };
        Ok(Transfer {
            response,
            total,
            resumed,
            expected,
        })
    }

    /// Fetch `path` with the token, passing a `Range` header on, and return
    /// the answer as it is (redirects are not followed).
    pub async fn fetch(
        &self,
        base: &str,
        token: &str,
        path: &str,
        range: Option<&str>,
    ) -> Result<reqwest::Response> {
        let mut req = self.long.get(Self::url(base, path)).bearer_auth(token);
        if let Some(range) = range {
            req = req.header(reqwest::header::RANGE, range);
        }
        req.send().await.map_err(unreachable)
    }

    fn url(base: &str, path: &str) -> String {
        format!("{}{path}", base.trim_end_matches('/'))
    }

    /// Check that `base` is a Kinora server and sign in.
    pub async fn sign_in(&self, base: &str, name: &str, password: &str) -> Result<SignedIn> {
        self.authenticate(base, name, password, false).await
    }

    pub async fn pair(&self, base: &str, code: &str) -> Result<SignedIn> {
        self.authenticate(base, "", code, true).await
    }

    async fn authenticate(
        &self,
        base: &str,
        name: &str,
        password: &str,
        pair: bool,
    ) -> Result<SignedIn> {
        let health = self
            .http
            .get(Self::url(base, "/api/health"))
            .send()
            .await
            .map_err(unreachable)?;
        let health: Value = serde_json::from_slice(
            &read_limited(check(health).await?, 64 * 1024).await?,
        )
        .map_err(|_| NetworkError::Unreachable("this address is not a Kinora server".into()))?;
        if health["name"] != "Kinora" {
            return Err(NetworkError::Unreachable(
                "this address is not a Kinora server".into(),
            ));
        }
        let (endpoint, body) = if pair {
            ("/api/auth/pair", json!({"code":password}))
        } else {
            (
                "/api/auth/login",
                json!({ "name": name, "password": password, "client": "Kinora desktop" }),
            )
        };
        let r = self
            .http
            .post(Self::url(base, endpoint))
            .json(&body)
            .send()
            .await
            .map_err(unreachable)?;
        if r.status() == StatusCode::TOO_MANY_REQUESTS {
            return Err(NetworkError::AccessDenied(
                "too many failed sign-ins; wait a few minutes and try again".into(),
            ));
        }
        let v: Value = serde_json::from_slice(&read_limited(check(r).await?, 64 * 1024).await?)
            .map_err(|e| NetworkError::Unreachable(e.to_string()))?;
        let token = v["token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.len() <= 128)
            .ok_or_else(|| NetworkError::Unreachable("the server sent no token".into()))?;
        let user_name: String = v["user"]["name"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(name)
            .chars()
            .take(MAX_NAME_CHARS)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        Ok(SignedIn {
            token: token.to_string(),
            user_name,
            is_admin: v["user"]["isAdmin"].as_bool().unwrap_or(false),
        })
    }

    /// Send a request and read a JSON answer (`Null` for 204).
    pub async fn call(
        &self,
        base: &str,
        token: &str,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let mut req = self
            .http
            .request(method, Self::url(base, path))
            .bearer_auth(token);
        if let Some(b) = body {
            req = req.json(b);
        }
        let r = check(req.send().await.map_err(unreachable)?).await?;
        if r.status() == StatusCode::NO_CONTENT {
            return Ok(Value::Null);
        }
        let value: Value = serde_json::from_slice(&read_limited(r, MAX_JSON).await?)
            .map_err(|e| NetworkError::Unreachable(e.to_string()))?;
        let mut values = 0;
        if !bounded(&value, 0, &mut values) {
            return Err(too_large());
        }
        Ok(value)
    }

    /// A text answer, such as an HLS playlist.
    pub async fn get_text(&self, base: &str, token: &str, path: &str) -> Result<String> {
        let r = self
            .http
            .get(Self::url(base, path))
            .bearer_auth(token)
            .send()
            .await
            .map_err(unreachable)?;
        let bytes = read_limited(check(r).await?, MAX_JSON).await?;
        String::from_utf8(bytes)
            .map_err(|_| NetworkError::Unreachable("the server's answer is not text".into()))
    }

    pub async fn get(&self, base: &str, token: &str, path: &str) -> Result<Value> {
        self.call(base, token, Method::GET, path, None).await
    }

    pub async fn post(&self, base: &str, token: &str, path: &str, body: &Value) -> Result<Value> {
        self.call(base, token, Method::POST, path, Some(body)).await
    }

    pub async fn delete(&self, base: &str, token: &str, path: &str) -> Result<Value> {
        self.call(base, token, Method::DELETE, path, None).await
    }

    /// End the session on the server (errors are ignored: the token is
    /// forgotten either way).
    pub async fn sign_out(&self, base: &str, token: &str) {
        let _ = self
            .call(base, token, Method::POST, "/api/auth/logout", None)
            .await;
    }

    /// Download `path` to `dest`. `Ok(false)` when the server has no such
    /// file.
    pub async fn download(&self, base: &str, token: &str, path: &str, dest: &Path) -> Result<bool> {
        let r = self
            .http
            .get(Self::url(base, path))
            .bearer_auth(token)
            .send()
            .await
            .map_err(unreachable)?;
        if r.status() == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        let bytes = read_limited(check(r).await?, MAX_IMAGE).await?;
        if let Some(dir) = dest.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        let tmp = dest.with_extension("part");
        tokio::fs::write(&tmp, &bytes).await?;
        tokio::fs::rename(&tmp, dest).await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn catalogue_download_uses_ranges_without_credentials() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/t/secret/video", listener.local_addr().unwrap());
        assert!(ServerClient::stream_transfer(&url, 0, false).await.is_err());
        let task = tokio::spawn(async move {
            for response in [
                "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\ndef",
                "200 OK\r\nContent-Type: text/html\r\n\r\nerror",
                "302 Found\r\nLocation: https://example.invalid\r\n\r\n",
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                assert!(request.contains("range: bytes=3-"));
                assert!(!request.contains("authorization:"));
                socket
                    .write_all(format!("HTTP/1.1 {response}").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let t = ServerClient::stream_transfer(&url, 3, true).await.unwrap();
        assert_eq!((t.resumed, t.total, t.expected), (true, Some(6), Some(3)));
        assert_eq!(t.response.bytes().await.unwrap().as_ref(), b"def");
        for _ in 0..2 {
            assert!(ServerClient::stream_transfer(&url, 3, true).await.is_err());
        }
        task.await.unwrap();
    }

    #[test]
    fn addresses_are_normalised() {
        assert_eq!(
            normalize_url("192.168.1.5:8686").unwrap(),
            "http://192.168.1.5:8686"
        );
        assert_eq!(
            normalize_url(" http://NAS.local:8686/ ").unwrap(),
            "http://nas.local:8686"
        );
        assert_eq!(
            normalize_url("https://media.example/api/health").unwrap(),
            "https://media.example"
        );
        assert_eq!(
            normalize_url("http://[::1]:8686").unwrap(),
            "http://[::1]:8686"
        );
        assert!(normalize_url("ftp://h").is_err());
        assert!(normalize_url("http://ada:pw@h:8686").is_err());
        assert!(normalize_url("http://").is_err());
    }

    #[test]
    fn content_ranges_are_read_strictly() {
        assert_eq!(
            content_range("bytes 1000-1999/2000"),
            Some((1000, 1999, Some(2000)))
        );
        assert_eq!(content_range("bytes 0-0/1"), Some((0, 0, Some(1))));
        assert_eq!(content_range("bytes 10-19/*"), Some((10, 19, None)));
        assert_eq!(content_range(" bytes 5-9/100 "), Some((5, 9, Some(100))));
        // An end before its start, an end outside the file, a wrong unit,
        // a missing part and numbers that overflow are refused.
        assert_eq!(content_range("bytes 10-9/100"), None);
        assert_eq!(content_range("bytes 0-100/100"), None);
        assert_eq!(content_range("items 0-9/10"), None);
        assert_eq!(content_range("bytes 0-9"), None);
        assert_eq!(content_range("bytes 0-/10"), None);
        assert_eq!(
            content_range("bytes 18446744073709551615-18446744073709551615/1"),
            None
        );
        assert_eq!(content_range("bytes 0-18446744073709551615/*"), None);
        assert_eq!(content_range(""), None);
    }
}
