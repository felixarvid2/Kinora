//! WebDAV shares (NAS web folders, Nextcloud, Apache `mod_dav`, rclone):
//! folder listings with `PROPFIND`, reads with ranged `GET`, HTTP Basic
//! authentication. Addresses are kept unencoded (`https://nas/dav/Movies/
//! Heat (1995)/Heat.mkv`), like `smb://` ones, and encoded per request.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::{Method, StatusCode};

use crate::{Entry, NetworkError, Result};

/// An `http(s)://host[:port]/path` address without credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DavLocation {
    pub secure: bool,
    pub host: String,
    pub port: Option<u16>,
    /// Decoded path, `/`-separated, without leading or trailing `/`.
    pub path: String,
}

fn percent_decode(s: &str) -> Option<String> {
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

fn percent_encode(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn segments(path: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for p in path.split('/').filter(|p| !p.is_empty()) {
        // Canonical addresses are unencoded, so a `%` that starts no valid
        // escape ("100% Wolf.mkv") is part of the name.
        let p = percent_decode(p).unwrap_or_else(|| p.to_string());
        if p == "." || p == ".." || p.contains('/') {
            return Err(NetworkError::InvalidAddress(format!(
                "{path}: the path cannot contain . or .."
            )));
        }
        out.push(p);
    }
    Ok(out)
}

impl DavLocation {
    pub fn parse(uri: &str) -> Result<Self> {
        let bad = |why: &str| NetworkError::InvalidAddress(format!("{uri}: {why}"));
        let trimmed = uri.trim();
        let lower = trimmed.to_ascii_lowercase();
        let (secure, rest) = if lower.starts_with("https://") {
            (true, &trimmed[8..])
        } else if lower.starts_with("http://") {
            (false, &trimmed[7..])
        } else {
            return Err(bad("expected http:// or https://"));
        };
        let rest = rest.split(['?', '#']).next().unwrap_or("");
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        if authority.contains('@') {
            return Err(bad(
                "put the user name in its own field, not in the address",
            ));
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) if !h.contains(']') || h.ends_with(']') => (
                h.to_string(),
                Some(p.parse().map_err(|_| bad("invalid port"))?),
            ),
            _ => (authority.to_string(), None),
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace()) {
            return Err(bad("missing server name"));
        }
        let default = if secure { 443 } else { 80 };
        Ok(Self {
            secure,
            host: host.to_ascii_lowercase(),
            port: port.filter(|p| *p != default),
            path: segments(path)?.join("/"),
        })
    }

    fn origin(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        match self.port {
            Some(p) => format!("{scheme}://{}:{p}", self.host),
            None => format!("{scheme}://{}", self.host),
        }
    }

    /// The canonical, unencoded address.
    pub fn uri(&self) -> String {
        if self.path.is_empty() {
            self.origin()
        } else {
            format!("{}/{}", self.origin(), self.path)
        }
    }

    /// The encoded URL to request; folders end with `/`.
    pub fn request_url(&self, folder: bool) -> String {
        let mut url = self.origin();
        for s in self.path.split('/').filter(|s| !s.is_empty()) {
            url.push('/');
            url.push_str(&percent_encode(s));
        }
        if folder || self.path.is_empty() {
            url.push('/');
        }
        url
    }

    pub fn join(&self, relative: &str) -> Result<Self> {
        let mut parts: Vec<String> = self
            .path
            .split('/')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        for p in relative.split(['/', '\\']).filter(|p| !p.is_empty()) {
            if p == "." || p == ".." {
                return Err(NetworkError::InvalidAddress(format!(
                    "{relative}: the path cannot contain . or .."
                )));
            }
            parts.push(p.to_string());
        }
        Ok(Self {
            path: parts.join("/"),
            ..self.clone()
        })
    }

    pub fn contains(&self, other: &DavLocation) -> bool {
        self.secure == other.secure
            && self.host == other.host
            && self.port == other.port
            && (self.path.is_empty()
                || other.path == self.path
                || other.path.starts_with(&format!("{}/", self.path)))
    }

    /// The path of `other` below this location, if it lies inside it.
    pub fn relative(&self, other: &DavLocation) -> Option<String> {
        if !self.contains(other) {
            return None;
        }
        let rest = other.path.strip_prefix(&self.path).unwrap_or(&other.path);
        Some(rest.trim_start_matches('/').to_string())
    }
}

/// What it takes to reach one saved WebDAV folder.
#[derive(Clone)]
pub struct DavSource {
    pub location: DavLocation,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for DavSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DavSource")
            .field("location", &self.location.uri())
            .field("username", &self.username)
            .field("password", &"<hidden>")
            .finish()
    }
}

/// Parse a `PROPFIND` multistatus body. Returns (decoded href path, entry)
/// pairs; the name is the last path segment.
pub(crate) fn parse_multistatus(xml: &str) -> Vec<(String, Entry)> {
    #[derive(Default)]
    struct Resp {
        href: String,
        is_dir: bool,
        size: u64,
        modified: Option<i64>,
        ok: bool,
    }
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut cur: Option<Resp> = None;
    let mut field = String::new();
    // A propstat whose status is not 2xx does not count.
    let mut propstat_ok = true;
    let mut pending = Resp::default();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                match name.as_str() {
                    "response" => cur = Some(Resp::default()),
                    "propstat" => {
                        propstat_ok = true;
                        pending = Resp::default();
                    }
                    "collection" => pending.is_dir = true,
                    _ => {}
                }
                field = name;
            }
            Ok(Event::Text(t)) => {
                let text = t.xml_content().map(|c| c.into_owned()).unwrap_or_default();
                let text = text.trim();
                if let Some(r) = cur.as_mut() {
                    match field.as_str() {
                        "href" => r.href.push_str(text),
                        "getcontentlength" => pending.size = text.parse().unwrap_or(0),
                        "getlastmodified" => {
                            pending.modified = httpdate::parse_http_date(text)
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                        }
                        "status" => {
                            propstat_ok = text
                                .split_whitespace()
                                .nth(1)
                                .is_some_and(|c| c.starts_with('2'))
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::GeneralRef(r)) => {
                // `&amp;` and friends inside an href.
                if field == "href"
                    && let Some(c) = cur.as_mut()
                {
                    let s = match r.as_ref() {
                        b"amp" => "&",
                        b"lt" => "<",
                        b"gt" => ">",
                        b"quot" => "\"",
                        b"apos" => "'",
                        _ => "",
                    };
                    c.href.push_str(s);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                match name.as_str() {
                    "propstat" => {
                        if propstat_ok && let Some(r) = cur.as_mut() {
                            r.ok = true;
                            r.is_dir |= pending.is_dir;
                            r.size = r.size.max(pending.size);
                            r.modified = r.modified.or(pending.modified);
                        }
                    }
                    "response" => {
                        if let Some(r) = cur.take()
                            && r.ok
                        {
                            // Absolute hrefs carry the origin; keep the path.
                            let path = match r.href.split_once("://") {
                                Some((_, rest)) => {
                                    rest.find('/').map_or("/", |i| &rest[i..]).to_string()
                                }
                                None => r.href.clone(),
                            };
                            let decoded = percent_decode(&path).unwrap_or(path);
                            let name = decoded
                                .trim_end_matches('/')
                                .rsplit('/')
                                .next()
                                .unwrap_or("")
                                .to_string();
                            out.push((
                                decoded,
                                Entry {
                                    name,
                                    is_dir: r.is_dir,
                                    size: if r.is_dir { 0 } else { r.size },
                                    modified: r.modified,
                                },
                            ));
                        }
                    }
                    _ => {}
                }
                field.clear();
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?><propfind xmlns="DAV:"><prop><resourcetype/><getcontentlength/><getlastmodified/></prop></propfind>"#;

fn status_error(status: StatusCode, what: &str) -> NetworkError {
    match status {
        StatusCode::UNAUTHORIZED => NetworkError::AuthFailed,
        StatusCode::FORBIDDEN => NetworkError::AccessDenied(what.to_string()),
        StatusCode::NOT_FOUND | StatusCode::GONE => NetworkError::NotFound(what.to_string()),
        s => NetworkError::Smb(format!("{what}: the server answered {s}")),
    }
}

fn request_error(e: reqwest::Error) -> NetworkError {
    if e.is_connect() || e.is_timeout() {
        NetworkError::Unreachable(e.to_string())
    } else {
        NetworkError::Smb(e.to_string())
    }
}

/// WebDAV sources by id, sharing one HTTP client.
pub struct DavPool {
    client: reqwest::Client,
    sources: Mutex<HashMap<i64, DavSource>>,
}

impl Default for DavPool {
    fn default() -> Self {
        Self::new()
    }
}

impl DavPool {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            // Credentials must not follow a redirect to another host.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("the HTTP client can be built");
        Self {
            client,
            sources: Mutex::new(HashMap::new()),
        }
    }

    pub fn register(&self, id: i64, source: DavSource) {
        self.sources.lock().unwrap().insert(id, source);
    }

    pub fn forget(&self, id: i64) {
        self.sources.lock().unwrap().remove(&id);
    }

    pub fn is_registered(&self, id: i64) -> bool {
        self.sources.lock().unwrap().contains_key(&id)
    }

    /// The registered source that contains `location` and the path below it.
    pub fn resolve(&self, location: &DavLocation) -> Option<(i64, String)> {
        self.sources
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, s)| {
                let rel = s.location.relative(location)?;
                Some((s.location.path.len(), *id, rel))
            })
            .max_by_key(|(len, id, _)| (*len, -*id))
            .map(|(_, id, rel)| (id, rel))
    }

    fn source(&self, id: i64) -> Result<DavSource> {
        self.sources
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or_else(|| NetworkError::NotFound(format!("network source {id}")))
    }

    fn request(&self, source: &DavSource, method: Method, url: &str) -> reqwest::RequestBuilder {
        let r = self.client.request(method, url);
        if source.username.is_empty() {
            r
        } else {
            r.basic_auth(&source.username, Some(&source.password))
        }
    }

    async fn list_at(&self, source: &DavSource, at: &DavLocation) -> Result<Vec<Entry>> {
        let url = at.request_url(true);
        let resp = self
            .request(source, Method::from_bytes(b"PROPFIND").unwrap(), &url)
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(PROPFIND_BODY)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(request_error)?;
        let status = resp.status();
        if status != StatusCode::MULTI_STATUS {
            return Err(status_error(status, &at.uri()));
        }
        let body = resp.text().await.map_err(request_error)?;
        let own = format!("/{}", at.path);
        let mut entries: Vec<Entry> = parse_multistatus(&body)
            .into_iter()
            .filter(|(href, _)| href.trim_end_matches('/') != own.trim_end_matches('/'))
            .map(|(_, e)| e)
            .filter(|e| !e.name.is_empty())
            .collect();
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    /// Folders and files at `relative` below the source's folder.
    pub async fn list(&self, id: i64, relative: &str) -> Result<Vec<Entry>> {
        let source = self.source(id)?;
        let at = source.location.join(relative)?;
        self.list_at(&source, &at).await
    }

    /// Open `relative` for ranged reads.
    pub async fn reader(&self, id: i64, relative: &str) -> Result<DavReader> {
        let source = self.source(id)?;
        let at = source.location.join(relative)?;
        let url = at.request_url(false);
        let resp = self
            .request(&source, Method::HEAD, &url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(request_error)?;
        if !resp.status().is_success() {
            return Err(status_error(resp.status(), &at.uri()));
        }
        let size = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| NetworkError::Smb(format!("{}: no file size", at.uri())))?;
        Ok(DavReader {
            request: self.request(&source, Method::GET, &url),
            size,
            name: at.uri(),
        })
    }

    /// Check that a source can be reached with its credentials. Returns
    /// how many entries its folder has.
    pub async fn test(&self, source: &DavSource) -> Result<usize> {
        Ok(self.list_at(source, &source.location).await?.len())
    }
}

/// Ranged reads of one file.
pub struct DavReader {
    request: reqwest::RequestBuilder,
    size: u64,
    name: String,
}

impl DavReader {
    pub fn size(&self) -> u64 {
        self.size
    }

    pub async fn read_at(&self, pos: u64, len: u64) -> Result<Vec<u8>> {
        if len == 0 || pos >= self.size {
            return Ok(Vec::new());
        }
        let end = (pos + len).min(self.size) - 1;
        let request = self
            .request
            .try_clone()
            .ok_or_else(|| NetworkError::Smb("request cannot be repeated".into()))?;
        let resp = request
            .header(reqwest::header::RANGE, format!("bytes={pos}-{end}"))
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(request_error)?;
        match resp.status() {
            StatusCode::PARTIAL_CONTENT => {}
            // A server that ignores ranges sends the whole file; only
            // accept that for a read from the start.
            StatusCode::OK if pos == 0 => {}
            s => return Err(status_error(s, &self.name)),
        }
        let mut bytes = resp.bytes().await.map_err(request_error)?.to_vec();
        bytes.truncate((end - pos + 1) as usize);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints_addresses() {
        let l = DavLocation::parse("https://NAS.local/dav/Movies%20HD/").unwrap();
        assert_eq!(
            (l.host.as_str(), l.port, l.path.as_str()),
            ("nas.local", None, "dav/Movies HD")
        );
        assert_eq!(l.uri(), "https://nas.local/dav/Movies HD");
        assert_eq!(l.request_url(true), "https://nas.local/dav/Movies%20HD/");
        let p = DavLocation::parse("http://127.0.0.1:8090/media").unwrap();
        assert_eq!(p.port, Some(8090));
        let f = p.join("Movies/Harbour Lights (2019)/a #1.mkv").unwrap();
        assert_eq!(
            f.request_url(false),
            "http://127.0.0.1:8090/media/Movies/Harbour%20Lights%20(2019)/a%20%231.mkv"
        );
        assert_eq!(
            p.relative(&f).as_deref(),
            Some("Movies/Harbour Lights (2019)/a #1.mkv")
        );
        assert_eq!(DavLocation::parse("http://h:80/x").unwrap().port, None);
        let pct = DavLocation::parse("http://h/100% Wolf.mkv").unwrap();
        assert_eq!(
            (pct.path.as_str(), pct.request_url(false).as_str()),
            ("100% Wolf.mkv", "http://h/100%25%20Wolf.mkv")
        );
        assert!(
            !DavLocation::parse("https://h/x")
                .unwrap()
                .contains(&DavLocation::parse("http://h/x/y").unwrap())
        );
        for bad in [
            "https://u:p@h/x",
            "ftp://h/x",
            "https:///x",
            "https://h/a/../b",
        ] {
            assert!(DavLocation::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_multistatus_from_different_servers() {
        // WsgiDAV style (ns0 prefix, relative hrefs).
        let wsgi = r#"<?xml version="1.0" encoding="utf-8" ?>
<ns0:multistatus xmlns:ns0="DAV:"><ns0:response><ns0:href>/media/Movies/</ns0:href><ns0:propstat><ns0:prop><ns0:resourcetype><ns0:collection /></ns0:resourcetype><ns0:getlastmodified>Sat, 05 Dec 2026 23:54:36 GMT</ns0:getlastmodified></ns0:prop><ns0:status>HTTP/1.1 200 OK</ns0:status></ns0:propstat></ns0:response>
<ns0:response><ns0:href>/media/Movies/Harbour%20Lights%20(2019)/</ns0:href><ns0:propstat><ns0:prop><ns0:resourcetype><ns0:collection /></ns0:resourcetype></ns0:prop><ns0:status>HTTP/1.1 200 OK</ns0:status></ns0:propstat></ns0:response>
<ns0:response><ns0:href>/media/Movies/Paper.Satellites.mkv</ns0:href><ns0:propstat><ns0:prop><ns0:resourcetype /><ns0:getcontentlength>4841480</ns0:getcontentlength><ns0:getlastmodified>Sat, 05 Dec 2026 23:54:36 GMT</ns0:getlastmodified></ns0:prop><ns0:status>HTTP/1.1 200 OK</ns0:status></ns0:propstat></ns0:response></ns0:multistatus>"#;
        let e = parse_multistatus(wsgi);
        assert_eq!(e.len(), 3);
        assert_eq!(e[1].0, "/media/Movies/Harbour Lights (2019)/");
        assert_eq!(
            (e[1].1.name.as_str(), e[1].1.is_dir),
            ("Harbour Lights (2019)", true)
        );
        assert_eq!(
            (e[2].1.name.as_str(), e[2].1.size, e[2].1.modified),
            ("Paper.Satellites.mkv", 4841480, Some(1796514876))
        );
        // Apache/Nextcloud style (D: prefix, absolute hrefs, & escaped,
        // a 404 propstat for an unknown property).
        let apache = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:"><D:response><D:href>https://nas/dav/Tom%20&amp;%20Jerry.mp4</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>12</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:getlastmodified/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response></D:multistatus>"#;
        let e = parse_multistatus(apache);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0, "/dav/Tom & Jerry.mp4");
        assert_eq!(
            (e[0].1.name.as_str(), e[0].1.size, e[0].1.is_dir),
            ("Tom & Jerry.mp4", 12, false)
        );
    }
}
