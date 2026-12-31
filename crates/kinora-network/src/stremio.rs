//! Remote Stremio stream resources. Configured URLs can contain credentials.
//! Only public labels and opaque selection keys cross the webview boundary.
use crate::{
    debrid::{DebridStream, Result},
    proxy::random_hex,
};
use reqwest::{
    Client, Url,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{net::IpAddr, sync::Arc, time::Duration};

const TORRENTIO: &str = "https://torrentio.strem.fun/manifest.json";
const LIMIT: usize = 4 * 1024 * 1024;

fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_multicast()
                || v.octets()[0] == 0
                || v.octets()[0] >= 240
                || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1])))
        }
        IpAddr::V6(v) => v.segments()[0] & 0xe000 == 0x2000,
    }
}

// Filter the actual connection addresses, including after media redirects.
pub(crate) struct PublicDns;
impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|a| public(a.ip()))
                .collect::<Vec<_>>();
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && match url.host() {
            Some(url::Host::Domain(d)) => !d.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(v)) => public(v.into()),
            Some(url::Host::Ipv6(v)) => public(v.into()),
            None => false,
        }
}

fn client(media: bool) -> Result<Client> {
    static MEDIA: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    static JSON: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    let redirects = if media {
        Policy::custom(|r| {
            if r.previous().len() < 6 && allowed(r.url()) {
                r.follow()
            } else {
                r.stop()
            }
        })
    } else {
        Policy::none()
    };
    crate::pooled_client(if media { &MEDIA } else { &JSON }, || {
        Client::builder()
            .no_proxy()
            .dns_resolver(Arc::new(PublicDns))
            .https_only(true)
            .redirect(redirects)
            .referer(false)
            .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(25))
            .build()
    })
    .map_err(|_| "addon_network")
}

/// Speculatively open only an unsigned, public media file.
pub async fn open_episode(source: &str) -> Result<DebridStream> {
    let url = Url::parse(source).map_err(|_| "addon_source")?;
    let filename = url.path().rsplit('/').next().unwrap_or_default().to_owned();
    if !allowed(&url)
        || url.query().is_some()
        || ![".mp4", ".mkv", ".webm", ".m4v"]
            .iter()
            .any(|ext| filename.to_ascii_lowercase().ends_with(ext))
    {
        return Err("addon_source");
    }
    DebridStream::from_addon(client(true)?, url, &filename).await
}

// A direct link normally goes straight to mpv, which accepts the queue
// entry before an expired link fails. Probe only the selected alternative
// with the same public HTTPS and redirect policy as the add-on resolver.
pub async fn check_play_source(source: &str) -> Result<()> {
    let url = Url::parse(source).map_err(|_| "addon_source")?;
    if !allowed(&url) {
        return Err("addon_source");
    }
    let response = client(true)?
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .map_err(|_| "addon_network")?;
    check_media_response(response.status(), response.headers())
}

fn check_media_response(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
) -> Result<()> {
    let content_type = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match status.as_u16() {
        401 | 403 => Err("addon_auth"),
        429 => Err("addon_limit"),
        404 | 410 | 416 => Err("addon_source"),
        200 | 206
            if !matches!(
                content_type.as_str(),
                "text/html" | "application/json" | "application/x-bittorrent"
            ) && headers
                .get(reqwest::header::CONTENT_LENGTH)
                .is_none_or(|v| v != "0") =>
        {
            Ok(())
        }
        200 | 204 | 206 => Err("addon_source"),
        _ => Err("addon_network"),
    }
}

async fn json(url: Url) -> Result<Value> {
    if !allowed(&url) {
        return Err("addon_url");
    }
    let mut res = client(false)?
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "addon_network")?;
    if !res.status().is_success() {
        return Err(match res.status().as_u16() {
            401 | 403 => "addon_auth",
            429 => "addon_limit",
            _ => "addon_network",
        });
    }
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| "addon_network")? {
        if data.len() + chunk.len() > LIMIT {
            return Err("addon_response");
        }
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| "addon_response")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub host: String,
    pub torrentio: bool,
    pub types: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Addon {
    pub info: Installed,
    // Persist only in the system keychain. Built-in Torrentio stores no token.
    manifest: String,
    account: Option<String>,
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

fn manifest_url(input: &str) -> Result<Url> {
    let input = input.trim();
    if input.len() > 4096 {
        return Err("addon_url");
    }
    let normalized = input
        .strip_prefix("stremio://")
        .map(|s| format!("https://{s}"));
    let url = Url::parse(normalized.as_deref().unwrap_or(input)).map_err(|_| "addon_url")?;
    if !allowed(&url) || !url.path().ends_with("/manifest.json") {
        return Err("addon_url");
    }
    Ok(url)
}

fn video_type(id: &str) -> Result<&'static str> {
    let mut parts = id.split(':');
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !parts
        .next()
        .and_then(|s| s.strip_prefix("tt"))
        .is_some_and(|s| (5..=10).contains(&s.len()) && digits(s))
    {
        return Err("addon_video");
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => Ok("movie"),
        (Some(s), Some(e), None) if digits(s) && digits(e) && s.len() <= 5 && e.len() <= 5 => {
            Ok("series")
        }
        _ => Err("addon_video"),
    }
}

fn supports(manifest: &Value, kind: &str) -> bool {
    let contains = |list: &Value| list.as_array().is_some_and(|a| a.iter().any(|i| i == kind));
    manifest["resources"].as_array().is_some_and(|resources| {
        resources.iter().any(|resource| {
            if resource != "stream" && resource["name"] != "stream" {
                return false;
            }
            let field = |key: &str| resource.get(key).unwrap_or(&manifest[key]);
            let prefixes = field("idPrefixes").as_array();
            contains(field("types"))
                && prefixes.is_none_or(|a| a.is_empty() || a.iter().any(|v| v == "tt"))
        })
    })
}

impl Addon {
    pub async fn install(input: Option<&str>, token: Option<&str>) -> Result<Self> {
        let torrentio = input.is_none();
        let url = manifest_url(input.unwrap_or(TORRENTIO))?;
        let mut addon = Self {
            info: Installed {
                id: random_hex(16),
                name: String::new(),
                host: url.host_str().unwrap_or_default().into(),
                torrentio,
                types: Vec::new(),
            },
            manifest: url.to_string(),
            account: None,
        };
        if torrentio {
            addon.account = Some(digest(token.ok_or("rd_auth")?));
        }
        let data = json(addon.endpoint(token, None)?).await?;
        if data["behaviorHints"]["configurationRequired"] == true {
            return Err("addon_config");
        }
        addon.info.types = ["movie", "series"]
            .into_iter()
            .filter(|kind| supports(&data, kind))
            .map(String::from)
            .collect();
        if addon.info.types.is_empty() || data["id"].as_str().is_none_or(str::is_empty) {
            return Err("addon_manifest");
        }
        addon.info.name = if torrentio {
            "Torrentio".into()
        } else {
            addon
                .label(&data["name"], None)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| addon.info.host.clone())
                .chars()
                .take(64)
                .collect()
        };
        Ok(addon)
    }

    pub fn replaces(&self, old: &Self) -> bool {
        self.info.torrentio && old.info.torrentio
            || self.manifest == old.manifest && self.info.torrentio == old.info.torrentio
    }

    pub fn authorized(&self, token: Option<&str>) -> bool {
        !self.info.torrentio
            || token.is_some_and(|s| {
                !s.is_empty()
                    && s.len() <= 1024
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    && self.account.as_deref() == Some(&digest(s))
            })
    }

    fn endpoint(&self, token: Option<&str>, video: Option<&str>) -> Result<Url> {
        let mut url = if self.info.torrentio {
            let key = token.filter(|_| self.authorized(token)).ok_or("rd_auth")?;
            // Never use a host provided by a manifest for this credential.
            Url::parse(&format!("https://torrentio.strem.fun/realdebrid={key}|debridoptions=nodownloadlinks,nocatalog/manifest.json")).map_err(|_|"addon_url")?
        } else {
            manifest_url(&self.manifest)?
        };
        if let Some(video) = video {
            let kind = video_type(video)?;
            if !self.info.types.iter().any(|v| v == kind) {
                return Err("addon_video");
            }
            url.path_segments_mut()
                .map_err(|_| "addon_url")?
                .pop()
                .push("stream")
                .push(kind)
                .push(&format!("{video}.json"));
        }
        Ok(url)
    }

    fn label(&self, raw: &Value, token: Option<&str>) -> Option<String> {
        let s = raw.as_str()?.trim();
        if s.contains("://")
            || token.is_some_and(|key| !key.is_empty() && s.contains(key))
            || self
                .manifest
                .split(['/', '?', '&', '=', '|'])
                .any(|part| part.len() >= 12 && part != "manifest.json" && s.contains(part))
        {
            return None;
        }
        Some(s.chars().take(512).collect())
    }

    pub async fn streams(&self, token: Option<&str>, video: &str) -> Result<Vec<Source>> {
        let data = json(self.endpoint(token, Some(video))?).await?;
        self.parse(&data, token)
    }

    // Stremio subtitle entries can include signed URLs. Only expose short
    // language tags, separately from any provider-declared spoken languages.
    fn languages(&self, fields: &[&Value], token: Option<&str>) -> Vec<String> {
        let mut result = Vec::new();
        for field in fields {
            let values = field
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(*field));
            for value in values.iter().take(32) {
                let raw = value
                    .get("lang")
                    .or_else(|| value.get("language"))
                    .or_else(|| value.get("iso_639_1"))
                    .unwrap_or(value);
                let Some(label) = self.label(raw, token) else {
                    continue;
                };
                let tag = label.to_ascii_lowercase().replace('_', "-");
                let mut parts = tag.split('-');
                let base = parts.next().unwrap_or_default();
                if !(2..=3).contains(&base.len())
                    || !base.bytes().all(|b| b.is_ascii_alphabetic())
                    || matches!(base, "und" | "unk" | "mul" | "zxx")
                    || tag.len() > 12
                    || !parts.all(|s| {
                        (2..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
                    })
                {
                    continue;
                }
                if !result.contains(&tag) {
                    result.push(tag);
                    if result.len() == 32 {
                        return result;
                    }
                }
            }
        }
        result
    }

    fn parse(&self, data: &Value, token: Option<&str>) -> Result<Vec<Source>> {
        let mut seen = std::collections::HashSet::new();
        let mut found = Vec::new();
        for row in data["streams"]
            .as_array()
            .ok_or("addon_response")?
            .iter()
            .take(500)
        {
            let hints = &row["behaviorHints"];
            if !hints["proxyHeaders"].is_null() {
                continue;
            }
            let name = self.label(&row["name"], token).unwrap_or_default();
            if name.to_ascii_lowercase().contains("[rd download]") {
                continue;
            }
            let title = self
                .label(&row["title"], token)
                .or_else(|| self.label(&row["description"], token))
                .unwrap_or_default();
            let filename = self
                .label(&hints["filename"], token)
                .filter(|s| !s.is_empty())
                .or_else(|| title.lines().next().map(str::to_owned))
                .unwrap_or_else(|| name.lines().next().unwrap_or("Stream").to_owned());
            let size = hints["videoSize"].as_u64();
            let file_idx = row["fileIdx"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok());
            let (url, hash) = if let Some(raw) = row["url"].as_str() {
                let Ok(url) = Url::parse(raw) else { continue };
                if !allowed(&url) || raw.len() > 16384 {
                    continue;
                }
                (Some(url), None)
            } else if let Some(hash) = row["infoHash"]
                .as_str()
                .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                (None, Some(hash.to_ascii_lowercase()))
            } else {
                continue;
            };
            let cached = url.is_some() && name.to_ascii_uppercase().contains("[RD+]");
            // A built-in Real-Debrid lookup must never fall back to P2P.
            if self.info.torrentio && !cached {
                continue;
            }
            // Stable across regenerated signed links. The URL itself stays in Rust.
            let identity = hash.as_deref().or_else(|| {
                url.as_ref()?
                    .path_segments()?
                    .find(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            });
            let key = digest(&format!(
                "{identity:?}|{file_idx:?}|{filename}|{size:?}|{name}|{cached}"
            ));
            if seen.insert(key.clone()) {
                let x = &row["x-kinora"];
                found.push(Source {
                    key,
                    name,
                    title,
                    filename,
                    size,
                    hash,
                    file_idx,
                    cached,
                    audio_languages: self.languages(
                        &[
                            &row["audioLanguages"],
                            &row["audioLanguage"],
                            &hints["audioLanguages"],
                            &x["audioLanguages"],
                        ],
                        token,
                    ),
                    subtitle_languages: self.languages(
                        &[
                            &row["subtitles"],
                            &row["subtitleLanguages"],
                            &hints["subtitleLanguages"],
                            &x["subtitleLanguages"],
                        ],
                        token,
                    ),
                    url,
                });
            }
        }
        found.sort_by_key(|s| !s.cached);
        Ok(found)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub key: String,
    pub name: String,
    pub title: String,
    pub filename: String,
    pub size: Option<u64>,
    pub hash: Option<String>,
    pub file_idx: Option<usize>,
    pub cached: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio_languages: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subtitle_languages: Vec<String>,
    #[serde(skip)]
    url: Option<Url>,
}

impl Source {
    pub async fn open(&self) -> Result<DebridStream> {
        let url = self.url.clone().ok_or("addon_source")?;
        DebridStream::from_addon(client(true)?, url, &self.filename).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn play_probe_distinguishes_dead_links_from_auth_limits_and_outages() {
        use reqwest::{StatusCode, header::*};
        let mut headers = HeaderMap::new();
        let status = |code| StatusCode::from_u16(code).unwrap();
        for code in [200, 206] {
            assert!(check_media_response(status(code), &headers).is_ok());
        }
        for (code, error) in [
            (401, "addon_auth"),
            (403, "addon_auth"),
            (404, "addon_source"),
            (410, "addon_source"),
            (429, "addon_limit"),
            (503, "addon_network"),
        ] {
            assert_eq!(check_media_response(status(code), &headers), Err(error));
        }
        for kind in [
            "Text/HTML; charset=utf-8",
            "application/x-bittorrent",
            "application/json",
        ] {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
            assert_eq!(
                check_media_response(status(200), &headers),
                Err("addon_source")
            );
        }
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
        headers.insert(CONTENT_LENGTH, HeaderValue::from_static("0"));
        assert_eq!(
            check_media_response(status(200), &headers),
            Err("addon_source")
        );
    }

    #[tokio::test]
    async fn automatic_selection_rejects_non_public_links_before_connecting() {
        for url in [
            "magnet:?xt=test",
            "http://example.test/x",
            "https://127.0.0.1/",
            "https://user@example.test/",
        ] {
            assert_eq!(check_play_source(url).await, Err("addon_source"));
        }
    }

    fn fixture(torrentio: bool) -> Addon {
        Addon {
            info: Installed {
                id: "0".repeat(32),
                name: "Test".into(),
                host: "provider.example".into(),
                torrentio,
                types: vec!["movie".into(), "series".into()],
            },
            manifest: "https://provider.example/private-configuration/manifest.json".into(),
            account: torrentio.then(|| digest("privateRDtoken")),
        }
    }

    #[test]
    fn manifest_support_and_endpoint_scope() {
        let manifest = json!({"resources":[{"name":"stream","types":["movie","series","anime"],"idPrefixes":["tt","kitsu"]}]});
        assert!(supports(&manifest, "movie") && supports(&manifest, "series"));
        assert!(!supports(
            &json!({"resources":["catalog"],"types":["movie"]}),
            "movie"
        ));
        assert!(!supports(
            &json!({"resources":["stream"],"types":["movie"],"idPrefixes":["foo"]}),
            "movie"
        ));
        assert!(supports(
            &json!({"resources":["stream"],"types":["movie"]}),
            "movie"
        ));
        let custom = fixture(false);
        let token = Some("privateRDtoken");
        assert_eq!(
            custom.endpoint(token, Some("tt1234567")).unwrap().as_str(),
            "https://provider.example/private-configuration/stream/movie/tt1234567.json"
        );
        let rd = fixture(true);
        assert!(!rd.authorized(Some("other")));
        assert!(rd.authorized(token));
        assert!(rd.endpoint(Some("other"), None).is_err());
        assert!(rd.endpoint(None, None).is_err());
        let url = rd.endpoint(token, Some("tt1234567:1:3")).unwrap();
        assert_eq!(url.host_str(), Some("torrentio.strem.fun"));
        assert!(url.path().contains("realdebrid=privateRDtoken"));
        assert!(url.path().ends_with("/stream/series/tt1234567:1:3.json"));
        for bad in [
            "tt1234567:1",
            "tt1234567:1:3/other",
            "ia:sample",
            "../manifest.json",
            "tt1234567?token",
        ] {
            assert!(rd.endpoint(token, Some(bad)).is_err());
        }
    }

    #[test]
    fn block_nonpublic_links_and_unsafe_manifests() {
        assert_eq!(
            manifest_url("stremio://provider.example/manifest.json")
                .unwrap()
                .scheme(),
            "https"
        );
        for bad in [
            "file:///etc/manifest.json",
            "http://provider.example/manifest.json",
            "https://user:pass@provider.example/manifest.json",
            "https://127.0.0.1/manifest.json",
            "https://[::ffff:192.168.1.1]/manifest.json",
            "https://provider.example/configure",
        ] {
            assert!(manifest_url(bad).is_err());
        }
        for ip in [
            "::1",
            "fc00::1",
            "169.254.169.254",
            "10.0.0.1",
            "100.64.0.1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
    }

    #[test]
    fn language_hints_are_bounded_and_do_not_leak_subtitle_urls() {
        let data = json!({"streams":[{
            "url":"https://provider.example/file",
            "audioLanguages":["swe", "SV_SE", "und", "privateRDtoken", "sv-SE"],
            "subtitles":[{"lang":"eng","url":"https://provider.example/privateRDtoken"},
                         {"language":"de-DE"}, {"lang":"unk"}, {"lang":"https://private.example"}]
        }]});
        let found = fixture(false).parse(&data, Some("privateRDtoken")).unwrap();
        let row = serde_json::to_value(&found[0]).unwrap();
        assert_eq!(row["audioLanguages"], json!(["swe", "sv-se"]));
        assert_eq!(row["subtitleLanguages"], json!(["eng", "de-de"]));
        assert!(!row.to_string().contains("private"));
    }

    #[test]
    fn rd_plus_is_file_specific_and_never_exposes_tokens_or_falls_back_to_peers() {
        let rd = fixture(true);
        let data = json!({"streams":[
            {"name":"[RD+] Torrentio\n1080p","title":"Show.S01E03.mkv\n1 GB","url":"https://torrentio.strem.fun/resolve/privateRDtoken/signed","behaviorHints":{"filename":"Show.S01E03.mkv","videoSize":700000}},
            {"name":"[RD download] Torrentio","url":"https://provider.example/file"},
            {"name":"Torrentio","infoHash":"a".repeat(40),"fileIdx":0},
            {"name":"[RD+] Torrentio","url":"https://127.0.0.1/file"},
            {"name":"[RD+] Torrentio","infoHash":"b".repeat(40)}
        ]});
        let found = rd.parse(&data, Some("privateRDtoken")).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].cached && found[0].hash.is_none());
        let safe = serde_json::to_string(&found).unwrap();
        assert!(!safe.contains("privateRDtoken") && !safe.contains("signed"));
        let mut refreshed = data.clone();
        refreshed["streams"][0]["url"] = json!("https://provider.example/renewed");
        assert_eq!(rd.parse(&refreshed, None).unwrap()[0].key, found[0].key);
        let other = fixture(false).parse(&data, None).unwrap();
        assert_eq!(other.len(), 3);
        assert_eq!(other[1].file_idx, Some(0));
        assert!(!other[2].cached);
    }
}
