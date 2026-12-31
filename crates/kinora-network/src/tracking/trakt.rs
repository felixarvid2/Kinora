use super::*;
use reqwest::Method;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Serialize, Deserialize)]
pub(super) struct Refresh {
    client: String,
    refresh: String,
    expires: i64,
}

/// The device_code stays in native memory. Only the short user_code, lifetime
/// and poll interval are displayed in the UI.
pub struct DeviceGrant {
    client: String,
    device: String,
    code: String,
    interval: Duration,
    next: Instant,
    expires: Instant,
}

impl DeviceGrant {
    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn wait_ms(&self) -> u64 {
        self.next
            .min(self.expires)
            .saturating_duration_since(Instant::now())
            .as_millis() as u64
            + 1
    }
    pub fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }
}

#[derive(PartialEq, Eq)]
pub struct History {
    pub title: String,
    pub watched: BTreeSet<u32>,
    id: u64,
    season: Option<u32>,
}

fn credentials(client: &str, data: Value, name: String) -> Result<Credentials> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let ttl = data["expires_in"]
        .as_i64()
        .filter(|n| (60..=366 * 86400).contains(n))
        .ok_or(AUTH)?;
    Ok(Credentials {
        access: token(data["access_token"].as_str().ok_or(AUTH)?)?.into(),
        name,
        trakt: Some(Refresh {
            client: client.into(),
            refresh: token(data["refresh_token"].as_str().ok_or(AUTH)?)?.into(),
            expires: data["created_at"]
                .as_i64()
                .unwrap_or(now)
                .min(now)
                .saturating_add(ttl),
        }),
    })
}

impl Tracker {
    pub async fn start(&self, client: &str) -> Result<DeviceGrant> {
        let client = client.trim();
        if !(8..=128).contains(&client.len())
            || !client
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(AUTH);
        }
        let data = send(
            self.http
                .post(format!("{}/device/code", self.auth))
                .json(&json!({"client_id":client})),
        )
        .await?;
        let ttl = data["expires_in"]
            .as_u64()
            .filter(|v| (1..=3600).contains(v))
            .ok_or(INVALID)?;
        let interval = Duration::from_secs(
            data["interval"]
                .as_u64()
                .filter(|v| (1..=300).contains(v))
                .ok_or(INVALID)?,
        );
        let now = Instant::now();
        let code = label(&data["user_code"])?;
        if code.len() > 32 || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(INVALID);
        }
        Ok(DeviceGrant {
            client: client.into(),
            device: token(data["device_code"].as_str().ok_or(AUTH)?)?.into(),
            code,
            interval,
            next: now + interval,
            expires: now + Duration::from_secs(ttl),
        })
    }

    pub async fn poll(&self, grant: &mut DeviceGrant) -> Result<Option<Credentials>> {
        if grant.expired() {
            return Err("watch_expired");
        }
        if Instant::now() < grant.next {
            return Ok(None);
        }
        grant.next = Instant::now() + grant.interval;
        let response = self
            .http
            .post(format!("{}/device/token", self.auth))
            .json(&json!({
                "code":grant.device,"client_id":grant.client
            }))
            .send()
            .await
            .map_err(|_| NETWORK)?;
        match response.status().as_u16() {
            400 => return Ok(None),
            429 => {
                let retry = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                    .unwrap_or_default();
                grant.interval = (grant.interval + Duration::from_secs(5))
                    .max(Duration::from_secs(retry.min(3600)));
                grant.next = Instant::now() + grant.interval;
                return Ok(None);
            }
            404 | 409 | 410 => return Err("watch_expired"),
            418 => return Err(AUTH),
            _ => (),
        }
        let mut account = credentials(&grant.client, read(response).await?, String::new())?;
        let settings = send(self.request(&account, Method::GET, "/users/settings")?).await?;
        account.name = label(&settings["user"]["username"])?;
        Ok(Some(account))
    }

    /// The caller serializes access and stores the replacement immediately.
    /// Trakt refresh tokens are single-use.
    pub async fn refreshed(&self, account: &Credentials) -> Result<Option<Credentials>> {
        let Some(info) = account.trakt.as_ref() else {
            return Ok(None);
        };
        if info.expires > OffsetDateTime::now_utc().unix_timestamp() + 60 {
            return Ok(None);
        }
        let response = self
            .http
            .post(format!("{}/token", self.auth))
            .json(&json!({
                "grant_type":"refresh_token","client_id":info.client,"refresh_token":info.refresh,
                "redirect_uri":"urn:ietf:wg:oauth:2.0:oob",
            }))
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if response.status().as_u16() == 400 {
            return Err(AUTH);
        }
        credentials(&info.client, read(response).await?, account.name.clone()).map(Some)
    }

    fn request(&self, account: &Credentials, method: Method, path: &str) -> Result<RequestBuilder> {
        let id = &account.trakt.as_ref().ok_or(AUTH)?.client;
        Ok(self
            .http
            .request(method, format!("{}{path}", self.trakt))
            .header("trakt-api-key", id)
            .header("trakt-api-version", "2")
            .header("content-type", "application/json")
            .bearer_auth(token(&account.access)?))
    }

    /// Resolve exactly one title, then read only that title's history.
    /// A partial list must never be treated as evidence of a missing play.
    pub async fn history(
        &self,
        account: &Credentials,
        imdb: &str,
        season: Option<u32>,
    ) -> Result<History> {
        if !imdb
            .strip_prefix("tt")
            .is_some_and(|s| (5..=12).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(MISSING);
        }
        let kind = if season.is_some() { "show" } else { "movie" };
        let matches = send(self.request(
            account,
            Method::GET,
            &format!("/search/imdb/{imdb}?type={kind}"),
        )?)
        .await?;
        let mut found = matches
            .as_array()
            .ok_or(INVALID)?
            .iter()
            .filter(|v| v[kind]["ids"]["imdb"].as_str() == Some(imdb));
        let item = &found.next().ok_or(MISSING)?[kind];
        if found.next().is_some() {
            return Err(MISSING);
        }
        let id = item["ids"]["trakt"]
            .as_u64()
            .filter(|&v| v > 0)
            .ok_or(MISSING)?;
        let mut history = History {
            title: label(&item["title"])?,
            id,
            season,
            watched: BTreeSet::new(),
        };
        for page in 1..=20 {
            let path = format!("/sync/history/{kind}s/{id}?page={page}&limit=100");
            let response = self
                .request(account, Method::GET, &path)?
                .send()
                .await
                .map_err(|_| NETWORK)?;
            let header = |key: &str| {
                response
                    .headers()
                    .get(key)
                    .and_then(|v| v.to_str().ok()?.parse::<usize>().ok())
            };
            let limit = header("x-pagination-limit").unwrap_or(100);
            let pages = header("x-pagination-page-count");
            let actual = header("x-pagination-page");
            let data = read(response).await?;
            let rows = data.as_array().ok_or(INVALID)?;
            if actual.is_some_and(|n| n != page) || limit == 0 {
                return Err(INVALID);
            }
            for row in rows {
                if row[kind]["ids"]["trakt"].as_u64() != Some(id) {
                    return Err(INVALID);
                }
                if let Some(selected) = season {
                    let episode = &row["episode"];
                    if episode["season"].as_u64().ok_or(INVALID)? == u64::from(selected) {
                        history.watched.insert(
                            episode["number"]
                                .as_u64()
                                .and_then(|n| n.try_into().ok())
                                .ok_or(INVALID)?,
                        );
                    }
                } else {
                    history.watched.insert(1);
                }
            }
            if season.is_none()
                || rows.is_empty()
                || pages.is_some_and(|n| n <= page)
                || (pages.is_none() && rows.len() < limit)
            {
                return Ok(history);
            }
        }
        Err("watch_limit")
    }

    pub async fn add_history(
        &self,
        account: &Credentials,
        history: &History,
        plays: &BTreeMap<u32, i64>,
    ) -> Result<()> {
        if plays.is_empty()
            || plays.len() > 500
            || plays.keys().any(|k| *k == 0 || history.watched.contains(k))
        {
            return Err("watch_changed");
        }
        let stamp = |t: i64| {
            OffsetDateTime::from_unix_timestamp(t)
                .ok()
                .filter(|_| t > 0)
                .and_then(|t| t.format(&Rfc3339).ok())
                .unwrap_or_else(|| "unknown".into())
        };
        let ids = json!({"trakt":history.id});
        let (key, payload) = if let Some(season) = history.season {
            let episodes: Vec<_> = plays
                .iter()
                .map(|(n, t)| json!({"number":n,"watched_at":stamp(*t)}))
                .collect();
            (
                "episodes",
                json!({"shows":[{"ids":ids,"seasons":[{"number":season,"episodes":episodes}]}]}),
            )
        } else {
            if plays.len() != 1 {
                return Err(INVALID);
            }
            let t = plays.get(&1).ok_or(INVALID)?;
            (
                "movies",
                json!({"movies":[{"ids":ids,"watched_at":stamp(*t)}]}),
            )
        };
        let data = send(
            self.request(account, Method::POST, "/sync/history")?
                .json(&payload),
        )
        .await
        .map_err(|_| UNCERTAIN)?;
        if data["added"][key].as_u64() != Some(plays.len() as u64) {
            return Err(UNCERTAIN);
        }
        Ok(())
    }
}
