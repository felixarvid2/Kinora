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
pub struct Transfer {
    pub response: reqwest::Response,
    /// The whole file's size, when the server says.
    pub total: Option<u64>,
    /// Whether the answer continues from the requested offset (`false`
    /// means it starts at byte 0).
    pub resumed: bool,
}

impl Default for ServerClient {
    fn default() -> Self {
        Self::new()
    }
}

fn unreachable(e: reqwest::Error) -> NetworkError {
    NetworkError::Unreachable(e.without_url().to_string())
}

async fn read_limited(mut r: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    if r.content_length().is_some_and(|l| l as usize > limit) {
        return Err(NetworkError::Unreachable(
            "the server's answer is too large".into(),
        ));
    }
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(unreachable)? {
        out.extend_from_slice(&chunk);
        if out.len() > limit {
            return Err(NetworkError::Unreachable(
                "the server's answer is too large".into(),
            ));
        }
    }
    Ok(out)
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
        .and_then(|v| v["error"].as_str().map(String::from))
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
        let resumed = response.status() == StatusCode::PARTIAL_CONTENT;
        let total = if resumed {
            response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit_once('/'))
                .and_then(|(_, t)| t.parse().ok())
        } else {
            response.content_length()
        };
        Ok(Transfer {
            response,
            total,
            resumed,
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
        let r = self
            .http
            .post(Self::url(base, "/api/auth/login"))
            .json(&json!({ "name": name, "password": password, "client": "Kinora desktop" }))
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
        Ok(SignedIn {
            token: token.to_string(),
            user_name: v["user"]["name"].as_str().unwrap_or(name).to_string(),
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
        serde_json::from_slice(&read_limited(r, MAX_JSON).await?)
            .map_err(|e| NetworkError::Unreachable(e.to_string()))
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
}
