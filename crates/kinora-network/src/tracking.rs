//! Optional, per-title history connections. No URLs, filenames, profile IDs,
//! source descriptions or access keys from other Kinora services enter these requests.
mod anilist;
#[cfg(test)]
mod tests;
mod trakt;

pub use anilist::Anime;
use reqwest::{Client, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
pub use trakt::{DeviceGrant, History};

pub type Result<T> = std::result::Result<T, &'static str>;
const AUTH: &str = "watch_auth";
const NETWORK: &str = "watch_network";
const INVALID: &str = "watch_response";
const MISSING: &str = "watch_match";
const RATE: &str = "watch_rate";
const UNCERTAIN: &str = "watch_uncertain";

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Trakt,
    AniList,
}

/// Serialize only into the OS credential store. No Debug implementation.
#[derive(Serialize, Deserialize)]
pub struct Credentials {
    name: String,
    access: String,
    trakt: Option<trakt::Refresh>,
}

impl Credentials {
    pub fn provider(&self) -> Provider {
        if self.trakt.is_some() {
            Provider::Trakt
        } else {
            Provider::AniList
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

pub struct Tracker {
    http: Client,
    auth: &'static str,
    trakt: &'static str,
    anime: &'static str,
}

impl Tracker {
    pub fn new() -> Result<Self> {
        Ok(Self {
            http: Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .timeout(Duration::from_secs(12))
                .connect_timeout(Duration::from_secs(6))
                .build()
                .map_err(|_| NETWORK)?,
            auth: "https://auth.trakt.tv/oauth",
            trakt: "https://api.trakt.tv",
            anime: "https://graphql.anilist.co",
        })
    }
}

fn label(value: &Value) -> Result<String> {
    let v = value.as_str().unwrap_or("").trim();
    if v.is_empty() || v.len() > 512 || v.chars().any(char::is_control) {
        return Err(INVALID);
    }
    Ok(v.to_owned())
}

fn token(value: &str) -> Result<&str> {
    if (8..=8192).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-~/+=".contains(&b))
    {
        Ok(value)
    } else {
        Err(AUTH)
    }
}

async fn read(mut response: Response) -> Result<Value> {
    match response.status().as_u16() {
        200 | 201 => (),
        401 | 403 => return Err(AUTH),
        404 => return Err(MISSING),
        429 => return Err(RATE),
        500..=599 => return Err(NETWORK),
        _ => return Err(INVALID),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return Err(INVALID);
        }
        bytes.extend(chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| INVALID)
}

async fn send(request: RequestBuilder) -> Result<Value> {
    read(request.send().await.map_err(|_| NETWORK)?).await
}
