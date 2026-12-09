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

    /// Take the next slot, waiting for it without holding the lock, so a
    /// [`RateLimiter::back_off`] from another task is never delayed.
    pub async fn acquire(&self) {
        let wake = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            if *next <= now {
                *next = now + self.interval;
                None
            } else {
                let wake = *next;
                *next = wake + self.interval;
                Some(wake)
            }
        };
        if let Some(wake) = wake {
            tokio::time::sleep_until(wake).await;
        }
    }

    /// Hold back every request to this service for `wait`, because it said
    /// it is busy (429) or failed (5xx). The wait is on the shared limiter,
    /// so the other lookups of the same service wait with this one instead
    /// of sending their requests into the outage.
    pub async fn back_off(&self, wait: Duration) {
        let mut next = self.next.lock().await;
        *next = (*next).max(Instant::now() + wait);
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
        Ok(Self {
            client: build_client(REQUEST_TIMEOUT)?,
            cache,
            limiters: Default::default(),
            intervals: HashMap::new(),
            read_cache: true,
        })
    }

    /// Use a different request timeout (tests: a service that answers too
    /// slowly).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        match build_client(timeout) {
            Ok(client) => self.client = client,
            Err(e) => tracing::warn!(error = %e, "keeping the previous HTTP client"),
        }
        self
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
            let resp = req.send().await.map_err(|e| network_error(provider, &e))?;
            let status = resp.status();
            if status.is_success() {
                return Ok(Some(
                    resp.text().await.map_err(|e| network_error(provider, &e))?,
                ));
            }
            if status.as_u16() == 404 {
                return Ok(None);
            }
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(MetadataError::Unauthorized(provider.to_string()));
            }
            // "I am busy" (429) and "I failed" (5xx) are usually for the
            // moment, so the request is retried; anything else is final.
            if (status.as_u16() == 429 || status.is_server_error()) && attempt < MAX_RETRIES {
                let wait = retry_after(&resp).unwrap_or(DEFAULT_BACKOFF);
                tracing::info!(
                    provider,
                    wait,
                    status = status.as_u16(),
                    "backing off; retrying"
                );
                limiter.back_off(Duration::from_secs(wait)).await;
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
            .map_err(|e| network_error(provider, &e))?;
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
                .map_err(|e| network_error(provider, &e))?
                .to_vec(),
        ))
    }
}

/// How many times a 429 or 5xx answer is retried, and the default wait
/// (seconds) between tries when the service does not send `Retry-After`.
const MAX_RETRIES: u32 = 2;
const DEFAULT_BACKOFF: u64 = 2;
/// The longest wait taken from `Retry-After`; a hostile service cannot
/// stall a matching run for longer than this.
const MAX_BACKOFF: u64 = 30;

/// The request timeout: a service that has not answered by then is
/// [`MetadataError::Timeout`], which does not stop the run.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

fn build_client(timeout: Duration) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| MetadataError::Network(e.to_string()))
}

/// `Retry-After` in seconds, clamped to [`MAX_BACKOFF`]. The header's other
/// form (an HTTP date) is not read: a wait of [`DEFAULT_BACKOFF`] is used
/// instead, which is enough for the services Kinora talks to.
fn retry_after(resp: &reqwest::Response) -> Option<u64> {
    let seconds = resp
        .headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(seconds.min(MAX_BACKOFF))
}

/// A request that could not be sent or answered. A timeout is told apart
/// from an unreachable service: the first is one slow answer, the second
/// says the network (or the service) is down.
fn network_error(provider: &str, e: &reqwest::Error) -> MetadataError {
    if e.is_timeout() {
        MetadataError::Timeout(provider.to_string())
    } else {
        MetadataError::Network(redact(&e.to_string()))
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

    /// A 429 or 5xx answer holds back the whole service, so the lookups
    /// sharing the limiter wait too, not only the one that was refused.
    #[tokio::test(start_paused = true)]
    async fn back_off_holds_every_lookup_of_that_service() {
        let l = RateLimiter::new(Duration::ZERO);
        l.acquire().await;
        l.back_off(Duration::from_secs(5)).await;
        let start = Instant::now();
        l.acquire().await;
        assert!(
            start.elapsed() >= Duration::from_secs(4),
            "the shared limiter did not wait: {:?}",
            start.elapsed()
        );
    }
}
