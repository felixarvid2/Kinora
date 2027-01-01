//! Real-Debrid REST v1. Playback uses the Real-Debrid API directly.
//! Neither original hoster links nor fresh playback URLs belong in history.
mod availability;
pub use availability::Availability;
mod stream;
use std::{
    collections::{HashMap, hash_map::RandomState},
    hash::BuildHasher,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};
pub use stream::{CastIdentity, CastRenewal, DebridStream};

use reqwest::{Client, Method, StatusCode, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;

const AGENT: &str = concat!("Kinora/", env!("CARGO_PKG_VERSION"));
const API: &str = "https://api.real-debrid.com/rest/1.0/";
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
pub type Result<T> = std::result::Result<T, &'static str>;

// Shared by the player and preloader even when they create new clients.
// Never retain a credential in the throttle table.
static SALT: LazyLock<RandomState> = LazyLock::new(RandomState::new);
static COOLDOWNS: LazyLock<Mutex<HashMap<u64, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn retry_delay(headers: &header::HeaderMap) -> Duration {
    headers
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            s.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
                httpdate::parse_http_date(s)
                    .ok()?
                    .duration_since(SystemTime::now())
                    .ok()
            })
        })
        .unwrap_or(Duration::from_secs(60))
        .clamp(Duration::from_secs(1), Duration::from_secs(86400))
}

#[derive(Clone)]
pub struct Debrid {
    client: Client,
    token: header::HeaderValue,
    origin: &'static str,
}

#[derive(Deserialize, Serialize)]
pub struct Torrent {
    #[serde(default, skip_serializing)]
    pub hash: String,
    pub id: String,
    pub filename: String,
    pub status: String,
    pub progress: f64,
}

#[derive(Deserialize, Serialize)]
pub struct File {
    pub id: usize,
    pub path: String,
    pub bytes: u64,
    pub selected: u8,
}

#[derive(Deserialize, Serialize)]
pub struct Info {
    pub status: String,
    pub progress: f64,
    #[serde(default)]
    pub files: Vec<File>,
    #[serde(default, skip_serializing)]
    links: Vec<String>,
}

impl Info {
    pub fn can_play(&self, file: usize) -> bool {
        self.link(file).is_ok_and(|link| !link.is_empty())
    }

    fn link(&self, file: usize) -> Result<&str> {
        if self.status != "downloaded" {
            return Err("rd_pending");
        }
        // Links are indexed by selected files, including non-video files.
        // Never guess if the service returned a combined archive.
        let mut selected = self.files.iter().filter(|f| f.selected == 1);
        if selected.clone().count() != self.links.len() {
            return Err("rd_file");
        }
        let index = selected.position(|f| f.id == file).ok_or("rd_file")?;
        self.links.get(index).map(String::as_str).ok_or("rd_file")
    }
}

fn id(value: &str) -> Result<&str> {
    if value.is_empty() || value.len() > 128 || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("rd_file");
    }
    Ok(value)
}

fn error(status: StatusCode, body: &[u8]) -> &'static str {
    let code = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error_code"].as_u64());
    match (status, code) {
        (StatusCode::UNAUTHORIZED, _) | (_, Some(8..=11)) => "rd_auth",
        (StatusCode::TOO_MANY_REQUESTS, _) | (_, Some(5)) => "rd_limit",
        (_, Some(22)) => "rd_access",
        (_, Some(19 | 23 | 24 | 28)) => "rd_premium",
        (StatusCode::FORBIDDEN, _) => "rd_access",
        (StatusCode::NOT_FOUND, _) | (_, Some(16 | 17 | 34 | 35)) => "rd_file",
        _ => "rd_request",
    }
}

/// Playback looks at most three pages deep. Never prefetch the next
/// page: dropping the caller during the delay cancels further requests.
pub struct TransferPages<'a> {
    api: &'a Debrid,
    page: u32,
}

impl TransferPages<'_> {
    pub async fn next(&mut self) -> Result<Option<Vec<Torrent>>> {
        if self.page > 3 {
            return Ok(None);
        }
        if self.page > 1 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let mut items = self.api.torrents(self.page).await?;
        items.truncate(50);
        self.page = if items.len() < 50 { 4 } else { self.page + 1 };
        Ok(Some(items))
    }
}

impl Debrid {
    pub fn transfer_pages(&self) -> TransferPages<'_> {
        TransferPages { api: self, page: 1 }
    }

    pub fn new(key: &str) -> Result<Self> {
        let key = key.trim();
        if key.is_empty() || key.len() > 1024 || key.contains(char::is_whitespace) {
            return Err("rd_auth");
        }
        let mut token =
            header::HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| "rd_auth")?;
        token.set_sensitive(true);
        static POOL: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
        let client = crate::pooled_client(&POOL, || {
            Client::builder()
                .user_agent(AGENT)
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(25))
                .build()
        })
        .map_err(|_| "rd_request")?;
        Ok(Self {
            client,
            token,
            origin: API,
        })
    }

    async fn request<T: DeserializeOwned>(
        &self,
        path: &str,
        field: Option<(&str, &str)>,
    ) -> Result<T> {
        let account = SALT.hash_one((self.origin, self.token.as_bytes()));
        if COOLDOWNS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&account)
            .is_some_and(|until| *until > Instant::now())
        {
            return Err("rd_limit");
        }
        let method = if field.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let mut req = self
            .client
            .request(method, format!("{}{path}", self.origin))
            .header(header::AUTHORIZATION, self.token.clone());
        if let Some((name, value)) = field {
            let body = url::form_urlencoded::Serializer::new(String::new())
                .append_pair(name, value)
                .finish();
            req = req
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body);
        }
        let mut response = req.send().await.map_err(|_| "rd_request")?;
        let status = response.status();
        let delay = retry_delay(response.headers());
        let limit = || {
            let now = Instant::now();
            let mut limits = COOLDOWNS.lock().unwrap_or_else(|e| e.into_inner());
            limits.retain(|_, until| *until > now);
            let until = now + delay;
            limits
                .entry(account)
                .and_modify(|old| *old = (*old).max(until))
                .or_insert(until);
        };
        if status == StatusCode::TOO_MANY_REQUESTS {
            limit();
            return Err("rd_limit");
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "rd_request")? {
            if body.len() + chunk.len() > MAX_RESPONSE {
                return Err("rd_request");
            }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let code = error(status, &body);
            if code == "rd_limit" {
                limit();
            }
            return Err(code);
        }
        let data = if status == StatusCode::NO_CONTENT {
            b"null".as_slice()
        } else {
            &body
        };
        serde_json::from_slice(data).map_err(|_| "rd_request")
    }

    pub async fn verify(&self) -> Result<()> {
        #[derive(Deserialize)]
        struct User {
            username: String,
        }
        let user: User = self.request("user", None).await?;
        if user.username.is_empty() {
            return Err("rd_auth");
        }
        Ok(())
    }

    pub async fn torrents(&self, page: u32) -> Result<Vec<Torrent>> {
        let items: Option<Vec<Torrent>> = self
            .request(&format!("torrents?page={}&limit=50", page.max(1)), None)
            .await?;
        Ok(items.unwrap_or_default())
    }

    pub async fn info(&self, torrent: &str) -> Result<Info> {
        self.request(&format!("torrents/info/{}", id(torrent)?), None)
            .await
    }

    /// Resolve exactly one already selected file. This operation never
    /// adds a torrent, changes its selection or opens a provider-supplied host.
    pub async fn cast_file(&self, info: &Info, file: usize) -> Result<Url> {
        let url = self.unrestrict(info.link(file)?).await?;
        if !stream::cdn(&url) {
            return Err("rd_access");
        }
        Ok(url)
    }

    /// An add-on may expose only the final CDN URL. In that case the
    /// server must find that exact download in its own authorised history.
    pub async fn previous_cast(&self, expired: &str, size: u64) -> Result<Url> {
        #[derive(Deserialize)]
        struct Download {
            download: String,
            link: String,
            filesize: u64,
        }
        let history: Vec<Download> = self.request("downloads?limit=100", None).await?;
        let item = history
            .into_iter()
            .find(|d| d.filesize == size && d.download == expired)
            .ok_or("rd_file")?;
        let url = self.unrestrict(&item.link).await?;
        if !stream::cdn(&url) {
            return Err("rd_access");
        }
        Ok(url)
    }

    /// A cloud availability report is only a hint. Reuse an existing
    /// transfer only when it has a distinct link for the requested file.
    pub async fn ready_transfer(
        &self,
        hash: &str,
        pick: impl Fn(&Info) -> Option<usize>,
    ) -> Result<Option<(String, usize, Info)>> {
        if hash.len() != 40 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Ok(None);
        }
        let mut seen = std::collections::HashSet::new();
        let mut pages = self.transfer_pages();
        while let Some(page) = pages.next().await? {
            for torrent in page {
                if torrent.status != "downloaded"
                    || !torrent.hash.eq_ignore_ascii_case(hash)
                    || !seen.insert(torrent.id.clone())
                {
                    continue;
                }
                let info = match self.info(&torrent.id).await {
                    Ok(info) => Some(info),
                    Err("rd_file") => None, // removed between listing and inspection
                    Err(e) => return Err(e),
                };
                if let Some(info) = info
                    && let Some(id) = pick(&info)
                    && info.can_play(id)
                {
                    return Ok(Some((torrent.id, id, info)));
                }
                if seen.len() == 4 {
                    return Ok(None);
                }
            }
        }
        Ok(None)
    }

    pub async fn add(&self, magnet: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Added {
            id: String,
        }
        if magnet.len() > 32768
            || !magnet.strip_prefix("magnet:?").is_some_and(|query| {
                url::form_urlencoded::parse(query.as_bytes()).any(|(key, value)| {
                    key == "xt" && value.to_ascii_lowercase().starts_with("urn:btih:")
                })
            })
        {
            return Err("rd_magnet");
        }
        let result: Added = self
            .request("torrents/addMagnet", Some(("magnet", magnet)))
            .await?;
        Ok(id(&result.id)?.to_owned())
    }

    pub async fn select(&self, torrent: &str, file: usize) -> Result<()> {
        self.request(
            &format!("torrents/selectFiles/{}", id(torrent)?),
            Some(("files", &file.to_string())),
        )
        .await
    }

    async fn unrestrict(&self, link: &str) -> Result<Url> {
        #[derive(Deserialize)]
        struct Unrestricted {
            download: String,
        }
        let result: Unrestricted = self
            .request("unrestrict/link", Some(("link", link)))
            .await?;
        let mut url = Url::parse(&result.download).map_err(|_| "rd_file")?;
        // Accounts with insecure downloads enabled can return an HTTP URL.
        // Only try its encrypted equivalent on Real-Debrid hosts.
        if url.scheme() == "http"
            && url
                .host_str()
                .is_some_and(|h| h.ends_with(".real-debrid.com") || h == "real-debrid.com")
        {
            url.set_scheme("https").map_err(|_| "rd_file")?;
        }
        if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
            return Err("rd_file");
        }
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_selected_files_map_to_links_and_secrets_stay_private() {
        let mut info: Info = serde_json::from_value(serde_json::json!({
            "status":"downloaded","progress":100,
            "files":[{"id":1,"path":"a.txt","bytes":3,"selected":1},
                     {"id":2,"path":"b.mkv","bytes":50,"selected":0},
                     {"id":7,"path":"c.mkv","bytes":80,"selected":1}],
            "links":["hidden1","hidden2"]
        }))
        .unwrap();
        assert!(info.can_play(7));
        assert!(!info.can_play(2));
        assert_eq!(info.link(7), Ok("hidden2"));
        assert_eq!(info.link(2), Err("rd_file"));
        assert!(!serde_json::to_string(&info).unwrap().contains("hidden"));
        info.links.pop();
        assert!(!info.can_play(7));
        assert_eq!(info.link(7), Err("rd_file"));
        assert!(id("../user").is_err());
        assert!(Debrid::new("token\nother").is_err());
        assert_eq!(error(StatusCode::UNAUTHORIZED, b"secret"), "rd_auth");
    }

    #[tokio::test]
    async fn api_contract_and_redirect_protection() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Debrid::new("test-token").unwrap();
        api.origin =
            Box::leak(format!("http://{}/", listener.local_addr().unwrap()).into_boxed_str());
        api.client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let task = tokio::spawn(async move {
            for (method, body, status, response) in [
                ("GET /user ", "", "200 OK", r#"{"username":"Tester"}"#),
                ("GET /torrents?page=1&limit=50 ", "", "204 No Content", ""),
                (
                    "GET /torrents?page=1&limit=50 ",
                    "",
                    "200 OK",
                    r#"[
                    {"id":"p","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","filename":"pack","status":"downloading","progress":5},
                    {"id":"q","hash":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","filename":"pack","status":"downloaded","progress":100},
                    {"id":"a","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","filename":"pack","status":"downloaded","progress":100},
                    {"id":"b","hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","filename":"pack","status":"downloaded","progress":100}
                ]"#,
                ),
                (
                    "GET /torrents/info/a ",
                    "",
                    "200 OK",
                    r#"{"status":"downloaded","progress":100,
                    "files":[{"id":2,"path":"s01e01.mkv","bytes":100000,"selected":1},{"id":6,"path":"s01e02.mkv","bytes":250000,"selected":0}],
                    "links":["hidden1"]}"#,
                ),
                (
                    "GET /torrents/info/b ",
                    "",
                    "200 OK",
                    r#"{"status":"downloaded","progress":100,
                    "files":[{"id":2,"path":"s01e01.mkv","bytes":100000,"selected":0},{"id":6,"path":"s01e02.mkv","bytes":250000,"selected":1}],
                    "links":["hidden2"]}"#,
                ),
                (
                    "POST /unrestrict/link ",
                    "link=hidden2",
                    "200 OK",
                    r#"{"download":"https://cache.real-debrid.com/d/new/video.mp4"}"#,
                ),
                (
                    "GET /downloads?limit=100 ",
                    "",
                    "200 OK",
                    r#"[{"download":"https://cache.real-debrid.com/d/old/video.mp4","filesize":250000,"link":"old"}]"#,
                ),
                (
                    "GET /downloads?limit=100 ",
                    "",
                    "200 OK",
                    r#"[{"download":"https://cache.real-debrid.com/d/different/video.mp4","filesize":250000,"link":"other"},{"download":"https://cache.real-debrid.com/d/old/video.mp4","filesize":250000,"link":"old"}]"#,
                ),
                (
                    "POST /unrestrict/link ",
                    "link=old",
                    "200 OK",
                    r#"{"download":"https://cache.real-debrid.com/d/fresh/video.mp4"}"#,
                ),
                (
                    "POST /torrents/addMagnet ",
                    "magnet=magnet%3A%3Fxt%3Durn%3Abtih%3Atest%26dn%3Ddemo",
                    "201 Created",
                    r#"{"id":"ab1"}"#,
                ),
                (
                    "POST /torrents/selectFiles/ab1 ",
                    "files=3",
                    "204 No Content",
                    "",
                ),
                (
                    "GET /torrents/info/ab1 ",
                    "",
                    "200 OK",
                    r#"{"status":"downloaded","progress":100,"files":[{"id":3,"path":"film.mp4","bytes":150000,"selected":1}],"links":["https://example.org/a"]}"#,
                ),
                (
                    "POST /unrestrict/link ",
                    "link=https%3A%2F%2Fexample.org%2Fa",
                    "200 OK",
                    r#"{"download":"https://example.org/film.mp4"}"#,
                ),
                (
                    "GET /user ",
                    "",
                    "302 Found\r\nLocation: https://example.invalid",
                    "",
                ),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![];
                loop {
                    let mut data = [0; 4096];
                    let n = socket.read(&mut data).await.unwrap();
                    assert!(n > 0);
                    buf.extend(&data[..n]);
                    if buf.ends_with(format!("\r\n\r\n{body}").as_bytes()) {
                        break;
                    }
                }
                let req = String::from_utf8(buf).unwrap();
                assert!(req.starts_with(method));
                assert!(
                    req.to_ascii_lowercase()
                        .contains("authorization: bearer test-token")
                );
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
            }
        });
        api.verify().await.unwrap();
        assert!(api.torrents(1).await.unwrap().is_empty());
        let (ready, id, info) = api
            .ready_transfer(&"a".repeat(40), |info| {
                info.files
                    .iter()
                    .find(|f| f.path.contains("s01e02"))
                    .map(|f| f.id)
            })
            .await
            .unwrap()
            .unwrap();
        let file = info.files.iter().find(|f| f.id == id).unwrap();
        assert_eq!((ready.as_str(), file.id, file.bytes), ("b", 6, 250000));
        assert!(info.can_play(id));
        let old = "https://cache.real-debrid.com/d/old/video.mp4";
        assert_eq!(api.cast_file(&info, 2).await, Err("rd_file"));
        assert_eq!(
            api.cast_file(&info, id).await.unwrap().path(),
            "/d/new/video.mp4"
        );
        assert_eq!(api.previous_cast(old, 999).await, Err("rd_file"));
        assert_eq!(
            api.previous_cast(old, 250000).await.unwrap().path(),
            "/d/fresh/video.mp4"
        );
        let torrent = api.add("magnet:?xt=urn:btih:test&dn=demo").await.unwrap();
        api.select(&torrent, 3).await.unwrap();
        assert_eq!(
            api.unrestrict(api.info(&torrent).await.unwrap().link(3).unwrap())
                .await
                .unwrap()
                .as_str(),
            "https://example.org/film.mp4"
        );
        assert_eq!(api.verify().await, Err("rd_request"));
        task.await.unwrap();
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::*;
    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    // Local account fixture. No mutations or unrestrict calls are allowed.
    async fn account(
        replies: Vec<(&'static str, &'static str, String)>,
    ) -> (Debrid, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Debrid::new("fixture").unwrap();
        api.origin =
            Box::leak(format!("http://{}/", listener.local_addr().unwrap()).into_boxed_str());
        api.client = Client::builder().no_proxy().build().unwrap();
        let server = tokio::spawn(async move {
            for (path, status, body) in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![];
                while !request.ends_with(b"\r\n\r\n") {
                    let mut buf = [0; 1024];
                    let count = socket.read(&mut buf).await.unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buf[..count]);
                }
                assert!(String::from_utf8_lossy(&request).starts_with(&format!("GET /{path} ")));
                socket.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            }
        });
        (api, server)
    }
    const FIRST: &str = "torrents?page=1&limit=50";
    const SECOND: &str = "torrents?page=2&limit=50";
    fn full_page() -> String {
        serde_json::Value::Array((1..=50).map(|id| json!({"hash":"b".repeat(40),"id":id.to_string(),"filename":"other","progress":100,"status":"downloaded"})).collect()).to_string()
    }
    #[tokio::test]
    async fn finds_transfer_51_only_if_the_requested_file_is_selected() {
        let (api,server)=account(vec![
            (FIRST,"200 OK",full_page()),
            (SECOND,"200 OK",json!([{"hash":"A".repeat(40),"id":"51","filename":"pack","progress":100,"status":"downloaded"}]).to_string()),
            ("torrents/info/51","200 OK",json!({"status":"downloaded","progress":100,"files":[{"id":7,"path":"S01E02.mkv","selected":1,"bytes":700000}],"links":["ok"]}).to_string())
        ]).await;
        let (id, file, _) = api
            .ready_transfer(&"a".repeat(40), |info| {
                info.files
                    .iter()
                    .find(|f| f.path == "S01E02.mkv")
                    .map(|f| f.id)
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!((id.as_str(), file), ("51", 7));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn paging_stops_on_denial_throttle_and_requested_budget() {
        let hash = "a".repeat(40);
        let (api, server) = account(vec![
            (FIRST, "200 OK", full_page()),
            (SECOND, "403 Forbidden", String::new()),
        ])
        .await;
        assert!(matches!(
            api.ready_transfer(&hash, |_| None).await,
            Err("rd_access")
        ));
        server.await.unwrap();
        let (api, server) = account(vec![(
            FIRST,
            "429 Too Many Requests\r\nRetry-After: 30",
            String::new(),
        )])
        .await;
        assert!(matches!(
            api.ready_transfer(&hash, |_| None).await,
            Err("rd_limit")
        ));
        server.await.unwrap();
        assert!(matches!(api.clone().info("x").await, Err("rd_limit")));
        let (api, server) = account(vec![
            (FIRST, "200 OK", full_page()),
            (SECOND, "200 OK", full_page()),
            ("torrents?page=3&limit=50", "200 OK", full_page()),
        ])
        .await;
        assert!(api.ready_transfer(&hash, |_| None).await.unwrap().is_none());
        server.await.unwrap();
    }
    #[tokio::test]
    async fn cancelling_lookup_never_starts_another_page() {
        let (api, server) = account(vec![(FIRST, "200 OK", full_page())]).await;
        let mut pages = api.transfer_pages();
        assert_eq!(pages.next().await.unwrap().unwrap().len(), 50);
        server.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(20), pages.next())
                .await
                .is_err()
        );
        assert_eq!(pages.page, 2);
    }
}
