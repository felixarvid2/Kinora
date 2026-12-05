//! A small HTTP layer shared by the providers: per-provider rate limiting,
//! retries on 429/503 with `Retry-After`, and a response cache in SQLite.

use std::collections::HashMap;
use std::time::Duration;

use kinora_db::Database;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::{MetadataError, Result};

/// Identifies Kinora to the services, as MusicBrainz requires.
pub const USER_AGENT: &str = concat!(
    "Kinora/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/felixarvid2/kinora )"
);

/// Spaces requests to one service at least `interval` apart. Callers wait
/// in turn, so a burst of lookups never exceeds the service's limit.
#[derive(Debug)]
pub struct RateLimiter {
    interval: Duration,
    next: Mutex<Instant>,
}

impl RateLimiter {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            next: Mutex::new(Instant::now()),
        }
    }

    pub async fn acquire(&self) {
        let mut next = self.next.lock().await;
        let now = Instant::now();
        if *next > now {
            tokio::time::sleep_until(*next).await;
        }
        *next = Instant::now().max(*next) + self.interval;
    }
}

/// Request limits per service. TVmaze allows 20 calls per 10 seconds,
/// MusicBrainz one per second; TMDB has no published hard limit but asks
/// clients to stay reasonable. The Cover Art Archive has no stated limit.
pub fn default_interval(provider: &str) -> Duration {
    match provider {
        "tvmaze" => Duration::from_millis(550),
        "musicbrainz" => Duration::from_millis(1100),
        "tmdb" => Duration::from_millis(60),
        _ => Duration::from_millis(250),
    }
}

/// How long cached responses stay valid.
pub const SEARCH_TTL: i64 = 7 * 24 * 3600;
pub const DETAILS_TTL: i64 = 14 * 24 * 3600;

/// Cheap to clone; clones share the rate limiters, so every lookup in the
/// app counts against the same per-service budget.
#[derive(Clone)]
pub struct Http {
    client: reqwest::Client,
    cache: Option<Database>,
    limiters: std::sync::Arc<std::sync::Mutex<HashMap<String, std::sync::Arc<RateLimiter>>>>,
    /// Overrides for tests: provider → interval.
    intervals: HashMap<String, Duration>,
    /// False for an explicit refresh: fetch again, then update the cache.
    read_cache: bool,
}

impl Http {
    pub fn new(cache: Option<Database>) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| MetadataError::Network(e.to_string()))?;
        Ok(Self {
            client,
            cache,
            limiters: Default::default(),
            intervals: HashMap::new(),
            read_cache: true,
        })
    }

    /// A clone that ignores cached responses (but still stores new ones),
    /// for when the user asks to refresh.
    pub fn uncached(&self) -> Self {
        Self {
            read_cache: false,
            ..self.clone()
        }
    }

    /// Use a different request interval for a provider (tests, or a provider
    /// whose limits differ).
    pub fn with_interval(mut self, provider: &str, interval: Duration) -> Self {
        self.intervals.insert(provider.to_string(), interval);
        self
    }

    fn limiter(&self, provider: &str) -> std::sync::Arc<RateLimiter> {
        let mut map = self.limiters.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(provider.to_string())
            .or_insert_with(|| {
                let interval = self
                    .intervals
                    .get(provider)
                    .copied()
                    .unwrap_or_else(|| default_interval(provider));
                std::sync::Arc::new(RateLimiter::new(interval))
            })
            .clone()
    }

    /// GET a JSON document. `cache_key` must not contain secrets (API keys
    /// are passed in `headers` or stripped by the caller). Returns `None` for
    /// 404, so "not found" is not an error.
    pub async fn get_json(
        &self,
        provider: &str,
        url: &str,
        cache_key: &str,
        headers: &[(&str, &str)],
        ttl: i64,
    ) -> Result<Option<serde_json::Value>> {
        if let Some(db) = &self.cache
            && self.read_cache
            && let Some(hit) = db.cache_get(provider, cache_key).await?
        {
            return Ok(Some(serde_json::from_str(&hit)?));
        }
        let Some(body) = self.get_text(provider, url, headers).await? else {
            return Ok(None);
        };
        let value: serde_json::Value = serde_json::from_str(&body)?;
        // Empty search results are not cached: a show added to the provider
        // tomorrow should be found when the user retries.
        if let Some(db) = &self.cache
            && !is_empty_result(&value)
        {
            db.cache_put(provider, cache_key, &body, ttl).await?;
        }
        Ok(Some(value))
    }

    async fn get_text(
        &self,
        provider: &str,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<Option<String>> {
        let limiter = self.limiter(provider);
        let mut attempt = 0;
        loop {
            limiter.acquire().await;
            let mut req = self.client.get(url).header("Accept", "application/json");
            for (k, v) in headers {
                req = req.header(*k, *v);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| MetadataError::Network(redact(&e.to_string())))?;
            let status = resp.status();
            if status.is_success() {
                return Ok(Some(
                    resp.text()
                        .await
                        .map_err(|e| MetadataError::Network(e.to_string()))?,
                ));
            }
            if status.as_u16() == 404 {
                return Ok(None);
            }
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(MetadataError::Unauthorized(provider.to_string()));
            }
            if (status.as_u16() == 429 || status.as_u16() == 503) && attempt < 2 {
                let wait = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(2)
                    .min(30);
                tracing::info!(provider, wait, "rate limited; retrying");
                tokio::time::sleep(Duration::from_secs(wait)).await;
                attempt += 1;
                continue;
            }
            return Err(MetadataError::Status(provider.to_string(), status.as_u16()));
        }
    }

    /// Download a binary resource (an image). Follows redirects.
    pub async fn get_bytes(&self, provider: &str, url: &str) -> Result<Option<Vec<u8>>> {
        let limiter = self.limiter(provider);
        limiter.acquire().await;
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| MetadataError::Network(redact(&e.to_string())))?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(MetadataError::Status(
                provider.to_string(),
                resp.status().as_u16(),
            ));
        }
        Ok(Some(
            resp.bytes()
                .await
                .map_err(|e| MetadataError::Network(e.to_string()))?
                .to_vec(),
        ))
    }
}

/// Remove `api_key=...` from messages so keys never reach logs or the UI.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("api_key=") {
        out.push_str(&rest[..i + 8]);
        out.push_str("***");
        rest = &rest[i + 8..];
        let end = rest
            .find(|c: char| c == '&' || c == ')' || c.is_whitespace())
            .unwrap_or(rest.len());
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Percent-encode a query value.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `[]`, or a search envelope whose result list is empty
/// (`{"results": []}`, `{"release-groups": []}`, `{"artists": []}`).
fn is_empty_result(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Array(a) => a.is_empty(),
        serde_json::Value::Object(o) => ["results", "release-groups", "artists"].iter().any(|k| {
            o.get(*k)
                .and_then(|x| x.as_array())
                .is_some_and(|a| a.is_empty())
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_search_results_are_recognised() {
        use serde_json::json;
        assert!(is_empty_result(&json!([])));
        assert!(is_empty_result(&json!({"results": [], "page": 1})));
        assert!(is_empty_result(&json!({"release-groups": [], "count": 0})));
        assert!(!is_empty_result(&json!({"results": [{"id": 1}]})));
        assert!(!is_empty_result(&json!({"id": 1, "seasons": []})));
    }

    #[test]
    fn redacts_keys() {
        assert_eq!(
            redact(
                "error sending request for url (https://api.themoviedb.org/3/search/movie?api_key=abc123&query=x)"
            ),
            "error sending request for url (https://api.themoviedb.org/3/search/movie?api_key=***&query=x)"
        );
        assert_eq!(redact("no key here"), "no key here");
    }

    #[test]
    fn encodes_queries() {
        assert_eq!(encode("Amélie & Co"), "Am%C3%A9lie%20%26%20Co");
    }

    #[tokio::test(start_paused = true)]
    async fn limiter_spaces_requests() {
        let l = RateLimiter::new(Duration::from_secs(1));
        let start = Instant::now();
        for _ in 0..3 {
            l.acquire().await;
        }
        // First call is immediate, then one per second.
        assert!(start.elapsed() >= Duration::from_secs(2));
        assert!(start.elapsed() < Duration::from_millis(2100));
    }
}
