//! Keep signed URLs out of mpv and ffmpeg. In particular Android's subtitle
//! extractor supports loopback HTTP but cannot open HTTPS itself.
use super::{Debrid, Result};
use crate::proxy::{parse_range, random_hex, read_head, respond_status, same_secret};
use reqwest::{Client, Response, StatusCode, Url, header};
use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
    time::timeout,
};

pub struct DebridStream {
    local: String,
    identity: CastIdentity,
    current: Arc<Mutex<Option<Url>>>,
    failure: Arc<Mutex<Option<&'static str>>>,
    task: JoinHandle<()>,
}

/// Check the exact file when a handed-off URL expired before the first
/// server read. Retain no original link, file name or fragment of video.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastIdentity {
    pub size: u64,
    header: String,
}

impl CastIdentity {
    fn new(size: u64, bytes: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        Self {
            size,
            header: format!("{:x}", Sha256::digest(bytes)),
        }
    }
}

/// The server checks its separate permission inside each renewal operation.
pub type CastRenewal =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn Future<Output = Result<Url>> + Send>> + Send + Sync>;

// Only the final RD CDN response may be handed to the paired server.
// Never transport add-on redirects, API endpoints, credentials or arbitrary URLs.
pub(super) fn cdn(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url
            .host_str()
            .is_some_and(|host| host.ends_with(".real-debrid.com") && host != "api.real-debrid.com")
        && url
            .path()
            .strip_prefix("/d/")
            .is_some_and(|path| !path.is_empty() && !path.starts_with('/'))
        && url.as_str().len() <= 8192
}

impl DebridStream {
    pub fn cast_identity(&self) -> &CastIdentity {
        &self.identity
    }
    pub fn cast_link(&self) -> Option<String> {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|url| cdn(url))
            .map(ToString::to_string)
    }

    pub async fn from_cast_link(link: &str) -> Result<Self> {
        Self::cast(link, None, None).await
    }

    pub async fn cast(
        link: &str,
        expected: Option<&CastIdentity>,
        renew: Option<CastRenewal>,
    ) -> Result<Self> {
        let url = Url::parse(link).map_err(|_| "rd_access")?;
        if !cdn(&url) {
            return Err("rd_access");
        }
        let client = Client::builder()
            .https_only(true)
            .no_proxy()
            .dns_resolver(Arc::new(crate::stremio::PublicDns))
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .user_agent(super::AGENT)
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| "rd_network")?;
        let load = |url| {
            Self::probe(
                client.clone(),
                url,
                "video.bin",
                Some(CastBlocks::default()),
            )
        };
        let mut media = match load(url).await {
            Err("rd_access" | "rd_expired") if renew.is_some() && expected.is_some() => {
                let fresh = renew.as_ref().ok_or("rd_access")?().await?;
                if !cdn(&fresh) {
                    return Err("rd_access");
                }
                load(fresh).await?
            }
            other => other?,
        };
        if expected.is_some_and(|id| id != &CastIdentity::new(media.size, &media.signature)) {
            return Err("rd_file");
        }
        media.renewal = renew.map(Renewal::Cast);
        media.listen().await
    }

    /// Resolve a provider's HTTPS link without exporting it to mpv or the UI.
    /// The actual size comes from the media server, never from a display hint.
    pub(crate) async fn from_addon(client: Client, url: Url, filename: &str) -> Result<Self> {
        Self::open(client, url, filename, None).await
    }

    async fn open(
        client: Client,
        url: Url,
        filename: &str,
        cast: Option<CastBlocks>,
    ) -> Result<Self> {
        Self::probe(client, url, filename, cast)
            .await?
            .listen()
            .await
    }

    async fn probe(
        client: Client,
        url: Url,
        filename: &str,
        cast: Option<CastBlocks>,
    ) -> Result<Media> {
        // A server-side encoder will usually close the first request
        // immediately after probing the header to seek to its segment.
        let probe = if cast.is_some() {
            format!("bytes=0-{}", CastBlocks::PAGE - 1)
        } else {
            "bytes=0-".into()
        };
        let response = media_get(&client, &url, Some(probe))
            .await
            .map_err(|_| "addon_network")?;
        let size = match response.status() {
            StatusCode::PARTIAL_CONTENT => response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.rsplit_once('/'))
                .and_then(|(_, n)| n.parse().ok()),
            StatusCode::OK => response.content_length(),
            status => return Err(media_error(status)),
        }
        .filter(|n| *n > 0)
        .ok_or("addon_source")?;
        let ext = filename
            .rsplit_once('.')
            .map(|(_, e)| e)
            .filter(|e| e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let mut media = Media {
            signature: vec![],
            renewal: (cdn(response.url()) && response.url() != &url)
                .then_some(Renewal::Redirect(url)),
            current: Arc::default(),
            refresh: Default::default(),
            url: response.url().clone(),
            client,
            path: format!("/{}/video.{ext}", random_hex(16)),
            size,
            initial: Mutex::default(),
            edges: Mutex::default(),
            cast: cast.map(|cache| Arc::new(Mutex::new(cache))),
            failure: Arc::default(),
        };
        media.validate(response).await?;
        Ok(media)
    }

    pub fn failure(&self) -> Option<&'static str> {
        *self.failure.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn url(&self) -> &str {
        &self.local
    }
}

impl Drop for DebridStream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// Retain the validated start of the response, not a second download. Only
// one loopback GET starting at byte zero can claim it. HEAD never consumes it.
struct InitialRead {
    prefix: Vec<u8>,
    body: Response,
}

// The player, then Cast, then every uncached seek read the container
// header and usually the cue/index table again. On the local player
// retain at most 512 KiB. Never share bytes between signed links.
const EDGE: u64 = 256 * 1024;

#[derive(Default)]
struct Window {
    start: u64,
    bytes: Vec<u8>,
}

impl Window {
    fn add(&mut self, start: u64, bytes: &[u8]) {
        let end = self.start + self.bytes.len() as u64;
        if self.bytes.is_empty() || start < self.start || start > end {
            self.start = start;
            self.bytes.clear();
        }
        let overlap = self.bytes.len() - (start - self.start) as usize;
        if let Some(extra) = bytes.get(overlap..) {
            self.bytes.extend_from_slice(extra);
        }
    }

    fn read(&self, start: u64, len: u64) -> Vec<u8> {
        let Some(at) = start.checked_sub(self.start) else {
            return Vec::new();
        };
        if at >= self.bytes.len() as u64 {
            return Vec::new();
        }
        let bytes = &self.bytes[at as usize..];
        bytes[..len.min(bytes.len() as u64) as usize].to_vec()
    }
}

#[derive(Default)]
struct Edges {
    head: Window,
    tail: Window,
}

impl Edges {
    fn add(&mut self, size: u64, at: u64, bytes: &[u8]) {
        if size < 2 * EDGE {
            return;
        }
        if at < EDGE && at <= self.head.bytes.len() as u64 {
            let count = bytes.len().min((EDGE - at) as usize);
            self.head.add(at, &bytes[..count]);
        }
        let start = at.max(size - EDGE);
        if start < at + bytes.len() as u64 {
            self.tail.add(start, &bytes[(start - at) as usize..]);
        }
    }

    fn read(&self, start: u64, end: u64) -> Vec<u8> {
        let len = end - start + 1;
        if start < EDGE {
            self.head.read(start, len)
        } else {
            self.tail.read(start, len)
        }
    }
}

// On the paired server FFmpeg reopens the input for every four seconds
// of video and for each subtitle window. Keep up to 8 MiB of recent
// read-ahead per Cast input. Each page contains only one *contiguous*
// range, so a seek into a hole always goes to the upstream reader.
#[derive(Default)]
struct CastBlocks {
    pages: std::collections::VecDeque<Window>,
    pending: Option<PendingRead>,
}

struct PendingRead {
    next: u64,
    end: u64,
    deadline: tokio::time::Instant,
    body: Response,
}

impl CastBlocks {
    const PAGES: usize = 32;
    const PAGE: u64 = 256 * 1024;
    const IDLE: Duration = Duration::from_secs(8);

    // FFmpeg deliberately closes the loopback socket at a segment boundary.
    // Pause polling the CDN body there. Only the exact continuation after
    // replaying cached bytes may take it, once, within this same session.
    fn park(cache: &Arc<Mutex<Self>>, next: u64, end: u64, body: Response) {
        let deadline = tokio::time::Instant::now() + Self::IDLE;
        cache.lock().unwrap_or_else(|e| e.into_inner()).pending = Some(PendingRead {
            next,
            end,
            deadline,
            body,
        });
        let weak = Arc::downgrade(cache);
        tokio::spawn(async move {
            tokio::time::sleep_until(deadline).await;
            if let Some(cache) = weak.upgrade() {
                let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
                if cache
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.deadline <= deadline)
                {
                    cache.pending = None;
                }
            }
        });
    }

    fn resume(&mut self, range: (u64, u64)) -> Option<Response> {
        let read = self.pending.as_ref()?;
        if (read.next, read.end) != range || tokio::time::Instant::now() >= read.deadline {
            return None;
        }
        self.pending.take().map(|p| p.body)
    }

    fn take(&mut self, at: u64) -> Option<Window> {
        let index = self
            .pages
            .iter()
            .position(|w| w.start / Self::PAGE == at / Self::PAGE)?;
        self.pages.remove(index)
    }

    fn add(&mut self, mut at: u64, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let count = bytes.len().min((Self::PAGE - at % Self::PAGE) as usize);
            let mut page = self.take(at).unwrap_or_else(|| {
                if self.pages.len() == Self::PAGES {
                    let mut oldest = self.pages.pop_back().unwrap();
                    oldest.bytes.clear();
                    oldest
                } else {
                    Window {
                        start: at,
                        bytes: Vec::with_capacity(Self::PAGE as usize),
                    }
                }
            });
            page.add(at, &bytes[..count]);
            self.pages.push_front(page);
            bytes = &bytes[count..];
            at += count as u64;
        }
    }

    fn read(&mut self, at: u64, end: u64) -> Vec<u8> {
        let Some(page) = self.take(at) else {
            return Vec::new();
        };
        let data = page.read(at, end - at + 1);
        self.pages.push_front(page);
        data
    }
}

// Retained only by the active reader. Never send provider credentials
// or the original redirect URL to a paired server.
enum Renewal {
    File(Debrid, String),
    Redirect(Url),
    Cast(CastRenewal),
}

struct Media {
    signature: Vec<u8>,
    renewal: Option<Renewal>,
    current: Arc<Mutex<Option<Url>>>,
    refresh: tokio::sync::Mutex<Option<tokio::time::Instant>>,
    initial: Mutex<Option<InitialRead>>,
    edges: Mutex<Edges>,
    cast: Option<Arc<Mutex<CastBlocks>>>,
    client: Client,
    url: Url,
    path: String,
    size: u64,
    failure: Arc<Mutex<Option<&'static str>>>,
}

fn media_error(status: StatusCode) -> &'static str {
    match status.as_u16() {
        401 | 403 | 451 => "rd_access",
        404 | 410 => "rd_expired",
        416 => "rd_range",
        429 => "rd_limit",
        _ => "rd_network",
    }
}

// Retry a short CDN interruption before a response body arrives. Only
// repeat the same media GET. Never replay a provider API operation, change
// the byte range, or retry a refusal or a server-requested backoff.
async fn media_get(client: &Client, url: &Url, range: Option<String>) -> Result<Response> {
    const DELAYS_MS: [u64; 2] = [150, 450];
    const RETRY_WINDOW: Duration = Duration::from_secs(4);
    let start = tokio::time::Instant::now();
    let mut delays = DELAYS_MS.into_iter();
    loop {
        let mut get = client
            .get(url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(range) = &range {
            get = get.header(header::RANGE, range);
        }
        let result = if delays.len() == DELAYS_MS.len() {
            get.send().await
        } else {
            // The first GET already has the client's connect/read timeouts.
            // Bound additional waiting for headers across both retries.
            let left = RETRY_WINDOW.saturating_sub(start.elapsed());
            timeout(left, get.send()).await.map_err(|_| "rd_network")?
        };
        let transient = match &result {
            Ok(response) => {
                matches!(response.status().as_u16(), 408 | 500 | 502..=504)
                    && !response.headers().contains_key(header::RETRY_AFTER)
            }
            Err(error) => (error.is_connect() || error.is_request()) && !error.is_redirect(),
        };
        if transient
            && let Some(ms) = delays.next()
            && start.elapsed() + Duration::from_millis(ms) < RETRY_WINDOW
        {
            drop(result);
            tokio::time::sleep(Duration::from_millis(ms)).await;
            continue;
        }
        return result.map_err(|_| "rd_network");
    }
}

impl Debrid {
    /// Use the exact transfer response that confirmed this file was ready.
    /// Always unrestrict a fresh URL and keep host links on the native side.
    pub async fn stream_file(&self, info: &super::Info, file: usize) -> Result<DebridStream> {
        // Separate client. Only the API sees the bearer header. A read
        // timeout permits a long movie without a whole-request deadline.
        static POOL: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
        let client = crate::pooled_client(&POOL, || {
            Client::builder()
                .user_agent(super::AGENT)
                .https_only(true)
                .referer(false)
                .redirect(reqwest::redirect::Policy::limited(5))
                .connect_timeout(Duration::from_secs(12))
                .read_timeout(Duration::from_secs(30))
                .build()
        })
        .map_err(|_| "rd_network")?;
        let link = info.link(file)?;
        let video = info.files.iter().find(|f| f.id == file).ok_or("rd_file")?;
        let ext = video
            .path
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .filter(|ext| ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
            .unwrap_or("bin");
        let mut media = Media {
            signature: vec![],
            client,
            renewal: Some(Renewal::File(self.clone(), link.to_owned())),
            current: Arc::default(),
            refresh: Default::default(),
            url: self.unrestrict(link).await?,
            path: format!("/{}/video.{ext}", random_hex(16)),
            size: video.bytes,
            initial: Mutex::default(),
            edges: Mutex::default(),
            cast: None,
            failure: Arc::default(),
        };
        media.check_link(self.unrestrict(link)).await?;
        media.listen().await
    }
}

impl Media {
    // Poll the second unrestrict request only on a stale or rejected link.
    // Never re-add the magnet or fall back to a local torrent.
    async fn check_link(&mut self, refresh: impl Future<Output = Result<Url>>) -> Result<()> {
        match self.probe().await {
            Err("rd_access" | "rd_expired") => {
                self.url = refresh.await?;
                self.probe().await
            }
            result => result,
        }
    }

    async fn fetch(&self, url: &Url, range: Option<(u64, u64)>) -> Result<Response> {
        let range_header = range.map(|(start, end)| format!("bytes={start}-{end}"));
        let response = media_get(&self.client, url, range_header).await?;
        match response.status() {
            StatusCode::OK if range.is_some_and(|(start, _)| start != 0) => return Err("rd_range"),
            StatusCode::OK => {}
            StatusCode::PARTIAL_CONTENT => {
                let (from, to) = range.unwrap_or((0, self.size - 1));
                let expected = format!("bytes {from}-{to}/{}", self.size);
                let actual = response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok());
                if actual != Some(expected.as_str()) {
                    return Err("rd_range");
                }
            }
            status => return Err(media_error(status)),
        }
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if mime.starts_with("text/")
            || mime.contains("json")
            || mime.contains("zip")
            || mime.contains("rar")
        {
            return Err("rd_content");
        }
        if response.status() == StatusCode::OK
            && response.content_length().is_some_and(|n| n != self.size)
        {
            return Err("rd_content");
        }
        Ok(response)
    }

    async fn probe(&mut self) -> Result<()> {
        if self.size == 0 {
            return Err("rd_file");
        }
        let response = self.fetch(&self.url, Some((0, self.size - 1))).await?;
        self.validate(response).await
    }

    async fn validate(&mut self, mut response: Response) -> Result<()> {
        if let Some(mime) = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
        {
            let mime = mime.to_ascii_lowercase();
            if mime.starts_with("text/")
                || ["json", "zip", "rar", "mpegurl", "dash+xml", "bittorrent"]
                    .iter()
                    .any(|t| mime.contains(t))
            {
                return Err("rd_content");
            }
        }
        let length = match response.status() {
            StatusCode::OK => self.size,
            StatusCode::PARTIAL_CONTENT => {
                let range = response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .ok_or("rd_range")?;
                let last = range
                    .strip_prefix("bytes 0-")
                    .and_then(|r| r.split_once('/'))
                    .and_then(|(end, _)| end.parse::<u64>().ok())
                    .filter(|&end| end < self.size)
                    .ok_or("rd_range")?;
                last + 1
            }
            _ => return Err("rd_content"),
        };
        let full = length == self.size;
        if response.content_length().is_some_and(|len| len != length) {
            return Err("rd_content");
        }
        let mut complete_prefix = true;
        let mut prefix = Vec::new();
        let retain_probe = !full && self.cast.is_some() && length <= CastBlocks::PAGE;
        let goal = if retain_probe {
            length as usize
        } else {
            length.min(1024) as usize
        };
        while prefix.len() < goal {
            let Some(chunk) = response.chunk().await.map_err(|_| "rd_network")? else {
                break;
            };
            // Bound retained data even if the server sends a giant first frame.
            if prefix.len() + chunk.len() > 256 * 1024 {
                complete_prefix = false;
                prefix.extend_from_slice(&chunk[..chunk.len().min(1024)]);
                break;
            }
            prefix.extend_from_slice(&chunk);
        }
        let data = prefix.trim_ascii_start();
        if prefix.is_empty()
            || (retain_probe && prefix.len() != goal)
            || (full && prefix.len() < self.size.min(32) as usize)
            || data.starts_with(b"#EXTM3U")
            || data.starts_with(b"<")
            || data.starts_with(b"{")
            || data.starts_with(b"PK\x03\x04")
            || data.starts_with(b"Rar!")
        {
            return Err("rd_content");
        }
        // Keep the final HTTPS location after redirects; never forward a
        // redirect, cookie or the original signed path to the player.
        // Preserve a bounded sample of the actual container. A provider
        // can redirect the same selection to another file of equal length.
        self.signature = prefix[..prefix.len().min(1024)].to_vec();
        self.url = response.url().clone();
        if retain_probe {
            self.remember(&response, 0, &prefix);
        } else if full && complete_prefix {
            *self.initial.get_mut().unwrap_or_else(|e| e.into_inner()) = Some(InitialRead {
                prefix,
                body: response,
            });
        }
        Ok(())
    }

    async fn listen(self) -> Result<DebridStream> {
        let listener = if self.cast.is_some() {
            // Avoid queuing megabytes of abandoned loopback reads each
            // time FFmpeg seeks to another index or keyframe.
            let socket = tokio::net::TcpSocket::new_v4().map_err(|_| "rd_local")?;
            let _ = socket.set_send_buffer_size(64 * 1024);
            socket
                .bind(([127, 0, 0, 1], 0).into())
                .map_err(|_| "rd_local")?;
            socket.listen(128).map_err(|_| "rd_local")?
        } else {
            TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|_| "rd_local")?
        };
        let local = format!(
            "http://{}{}",
            listener.local_addr().map_err(|_| "rd_local")?,
            self.path
        );
        let current = self.current.clone();
        *current.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.url.clone());
        let failure = self.failure.clone();
        let identity = CastIdentity::new(self.size, &self.signature);
        let media = Arc::new(self);
        // A cancelled or superseded open may never send its first GET.
        let weak = Arc::downgrade(&media);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(8)).await;
            if let Some(media) = weak.upgrade() {
                media
                    .initial
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
            }
        });
        let task = tokio::spawn(async move {
            let mut active = JoinSet::new();
            while let Ok((socket, peer)) = listener.accept().await {
                while active.try_join_next().is_some() {}
                if !peer.ip().is_loopback() || active.len() >= 16 {
                    continue;
                }
                let media = media.clone();
                active.spawn(async move {
                    let _ = media.serve(socket).await;
                });
            }
        });
        Ok(DebridStream {
            local,
            identity,
            current,
            task,
            failure,
        })
    }

    fn latest(&self) -> Url {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| self.url.clone())
    }

    async fn read_or_renew(&self, range: Option<(u64, u64)>) -> Result<Response> {
        let old = self.latest();
        let stale = match self.fetch(&old, range).await {
            Err(code @ ("rd_access" | "rd_expired")) => code,
            result => return result,
        };
        let Some(source) = &self.renewal else {
            return Err(stale);
        };
        // Video, subtitle extraction and seeking may fail together. Share
        // renewal only, not the actual responses or byte offsets.
        let mut last = self.refresh.lock().await;
        let current = self.latest();
        if current != old {
            drop(last);
            return self.fetch(&current, range).await;
        }
        if last.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
            return Err(stale);
        }
        *last = Some(tokio::time::Instant::now());
        let next = match source {
            Renewal::File(api, link) => api.unrestrict(link).await?,
            Renewal::Redirect(original) => original.clone(),
            Renewal::Cast(renew) => {
                let next = renew().await?;
                if !cdn(&next) {
                    return Err("rd_access");
                }
                next
            }
        };
        let next = if self.signature.is_empty() {
            next
        } else {
            let mut probe = self
                .fetch(&next, Some((0, self.signature.len() as u64 - 1)))
                .await?;
            if cdn(&old) && !cdn(probe.url()) {
                return Err("rd_access");
            }
            let mut expected = self.signature.as_slice();
            while !expected.is_empty() {
                let chunk = probe
                    .chunk()
                    .await
                    .map_err(|_| "rd_network")?
                    .ok_or("rd_content")?;
                let count = chunk.len().min(expected.len());
                if expected[..count] != chunk[..count] {
                    return Err("rd_file");
                }
                expected = &expected[count..];
            }
            probe.url().clone()
        };
        // Require the original size, range and file selection. Never
        // splice a new full body into a partially delivered response.
        let response = self
            .fetch(&next, Some(range.unwrap_or((0, self.size - 1))))
            .await?;
        if response.status() == StatusCode::OK && response.content_length() != Some(self.size) {
            return Err("rd_content");
        }
        if cdn(&old) && !cdn(response.url()) {
            return Err("rd_access");
        }
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Some(response.url().clone());
        Ok(response)
    }

    async fn request(&self, range: Option<(u64, u64)>) -> Result<Response> {
        let held = self.cast.as_ref().zip(range).and_then(|(cache, range)| {
            cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .resume(range)
        });
        let result = match held {
            Some(body) => Ok(body),
            None => self.read_or_renew(range).await,
        };
        *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = result.as_ref().err().copied();
        result
    }

    fn remember(&self, response: &Response, start: u64, bytes: &[u8]) {
        if response.status() != StatusCode::PARTIAL_CONTENT {
            return;
        }
        if let Some(cast) = &self.cast {
            cast.lock()
                .unwrap_or_else(|e| e.into_inner())
                .add(start, bytes);
        } else if start < EDGE || start + bytes.len() as u64 > self.size.saturating_sub(EDGE) {
            self.edges
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .add(self.size, start, bytes);
        }
    }

    fn cached(&self, start: u64, end: u64) -> Vec<u8> {
        if let Some(cast) = &self.cast {
            cast.lock()
                .unwrap_or_else(|e| e.into_inner())
                .read(start, end)
        } else {
            self.edges
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .read(start, end)
        }
    }

    async fn serve(&self, mut socket: TcpStream) -> io::Result<()> {
        let Ok(Ok(Some(head))) = timeout(Duration::from_secs(8), read_head(&mut socket)).await
        else {
            return Ok(());
        };
        if !same_secret(&head.target, &self.path) {
            return respond_status(&mut socket, "404 Not Found").await;
        }
        if !matches!(head.method.as_str(), "GET" | "HEAD") {
            return respond_status(&mut socket, "405 Method Not Allowed").await;
        }
        let size = self.size;
        let Ok(range) = parse_range(head.range.as_deref(), size) else {
            return socket.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
        };
        let mut prefix = Vec::new();
        let initial = if head.method == "GET" && range.is_none_or(|(start, _)| start == 0) {
            self.initial
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
        } else {
            None
        };
        let (start, end) = range.unwrap_or((0, size - 1));
        let body = if head.method == "HEAD" {
            None
        } else if let Some(read) = initial {
            prefix = read.prefix;
            let n = size.min(prefix.len() as u64) as usize;
            self.remember(&read.body, 0, &prefix[..n]);
            Some(read.body)
        } else {
            prefix = self.cached(start, end);
            if prefix.is_empty() {
                match self.request(range).await {
                    Ok(response) => Some(response),
                    Err(_) => return respond_status(&mut socket, "502 Bad Gateway").await,
                }
            } else {
                None
            }
        };
        let (status, mut remaining) = match range {
            Some((start, end)) => (
                format!("206 Partial Content\r\nContent-Range: bytes {start}-{end}/{size}"),
                end - start + 1,
            ),
            None => ("200 OK".to_string(), size),
        };
        let mime = crate::proxy::content_type(&self.path);
        let headers = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {remaining}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(headers.as_bytes()).await?;
        if head.method == "HEAD" {
            return Ok(());
        }
        let n = remaining.min(prefix.len() as u64) as usize;
        socket.write_all(&prefix[..n]).await?;
        remaining -= n as u64;
        if remaining == 0 {
            return Ok(());
        }
        let mut response = if let Some(response) = body {
            response
        } else {
            // Write one cached page at a time without holding the lock
            // across a socket write. Resume at the first missing byte.
            while self.cast.is_some() {
                let more = self.cached(end + 1 - remaining, end);
                if more.is_empty() {
                    break;
                }
                socket.write_all(&more).await?;
                remaining -= more.len() as u64;
                if remaining == 0 {
                    return Ok(());
                }
            }
            // Kinora's loopback demuxers often close an open-ended probe
            // immediately after reading the header to seek to the index.
            // Avoid a redundant provider request in that case.
            let mut probe = [0];
            if matches!(
                timeout(Duration::from_millis(8), socket.peek(&mut probe)).await,
                Ok(Ok(0) | Err(_))
            ) {
                return Ok(());
            }
            let Ok(response) = self.request(Some((end + 1 - remaining, end))).await else {
                return Ok(());
            };
            response
        };
        // Preserve the exact byte offset after an interrupted response,
        // even when we already served part of the range from memory.
        let mut retries = 0;
        while remaining != 0 {
            let at = end + 1 - remaining;
            let Ok(Some(chunk)) = response.chunk().await else {
                if retries >= 2 {
                    *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some("rd_network");
                    break;
                }
                retries += 1;
                let Ok(next) = self.request(Some((at, end))).await else {
                    break;
                };
                response = next;
                continue;
            };
            let n = remaining.min(chunk.len() as u64) as usize;
            self.remember(&response, at, &chunk[..n]);
            if let Err(error) = socket.write_all(&chunk[..n]).await {
                if let Some(cache) = &self.cast
                    && response.status() == StatusCode::PARTIAL_CONTENT
                    && remaining > n as u64
                {
                    CastBlocks::park(cache, at + n as u64, end, response);
                }
                return Err(error);
            }
            remaining -= n as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_final_real_debrid_cdn_urls_can_be_shared() {
        assert!(cdn(&Url::parse(
            "https://20.download.real-debrid.com/d/opaque/episode.mkv"
        )
        .unwrap()));
        for link in [
            "http://20.download.real-debrid.com/d/test",
            "https://api.real-debrid.com/d/opaque",
            "https://20.download.real-debrid.com.invalid/d/test",
            "https://20.download.real-debrid.com:8443/d/test",
            "https://user:pass@20.download.real-debrid.com/d/test",
            "https://20.download.real-debrid.com/d/test?key=private",
            "https://torrentio.strem.fun/secret/play/test",
            "https://127.0.0.1/d/opaque",
            "file:///etc/hosts",
        ] {
            assert!(matches!(
                DebridStream::from_cast_link(link).await,
                Err("rd_access")
            ));
        }
    }
    use tokio::io::AsyncReadExt;

    async fn media(replies: Vec<(&'static str, &str)>) -> (Media, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!(
            "http://{}/signed?private",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let replies: Vec<_> = replies
            .into_iter()
            .map(|(range, text)| (range, text.to_owned()))
            .collect();
        let task = tokio::spawn(async move {
            for (range, reply) in replies {
                let (mut socket, _) = timeout(Duration::from_secs(8), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_lowercase();
                assert!(request.contains(range));
                assert!(!request.contains("authorization:") && !request.contains("cookie:"));
                socket
                    .write_all(format!("HTTP/1.1 {reply}").as_bytes())
                    .await
                    .unwrap();
            }
        });
        (
            Media {
                signature: vec![],
                client: Client::builder().no_proxy().build().unwrap(),
                renewal: None,
                current: Arc::default(),
                refresh: Default::default(),
                url,
                path: "/test/video.mkv".into(),
                size: 10,
                initial: Mutex::default(),
                edges: Mutex::default(),
                cast: None,
                failure: Arc::default(),
            },
            task,
        )
    }

    #[test]
    fn retain_only_contiguous_container_edges() {
        let size = 8 * EDGE;
        let mut edges = Edges::default();
        edges.add(size, 0, &[1, 2]);
        edges.add(size, 1, &[2, 3]);
        edges.add(size, 5, &[6]);
        assert_eq!(edges.read(0, 6), [1, 2, 3]);
        assert!(edges.read(4, 6).is_empty());
        edges.add(size, size - 4, &[4, 3, 2, 1]);
        assert_eq!(edges.read(size - 3, size - 2), [3, 2]);
        let mut edges = Edges::default();
        edges.add(size, 0, &vec![7; size as usize]);
        assert_eq!(edges.head.bytes.len(), EDGE as usize);
        assert_eq!(edges.tail.bytes.len(), EDGE as usize);
        assert!(edges.read(EDGE, 2 * EDGE).is_empty());
    }

    #[test]
    fn cast_windows_are_bounded_isolated_and_never_fill_holes() {
        let mut blocks = CastBlocks::default();
        let p = CastBlocks::PAGE;
        blocks.add(p - 3, b"abcdef");
        assert_eq!(blocks.read(p - 2, p + 1), b"bc");
        assert_eq!(blocks.read(p, p + 1), b"de");
        assert!(CastBlocks::default().read(p, p + 1).is_empty());
        blocks.add(p + 8, b"xx");
        assert!(blocks.read(p + 3, p + 9).is_empty());
        assert_eq!(blocks.read(p + 8, p + 9), b"xx");
        for n in 2..CastBlocks::PAGES {
            blocks.add(n as u64 * p, b"y");
        }
        assert_eq!(blocks.read(p - 1, p), b"c");
        blocks.add(p * CastBlocks::PAGES as u64, b"z");
        assert_eq!(blocks.pages.len(), CastBlocks::PAGES);
        assert!(blocks.read(p + 8, p + 9).is_empty());
        assert_eq!(blocks.read(p - 1, p), b"c");
        assert!(
            blocks
                .pages
                .iter()
                .all(|w| w.bytes.capacity() <= p as usize)
        );
    }

    #[tokio::test]
    async fn cast_continuation_is_exact_single_use_and_released_after_a_pause() {
        let reply = (
            "range: bytes=3-9",
            "206 Partial Content\r\nContent-Range: bytes 3-9/10\r\nContent-Length: 7\r\n\r\n3456789",
        );
        let (video, server) = media(vec![reply, reply]).await;
        let cache = Arc::new(Mutex::new(CastBlocks::default()));
        let fetch = || video.request(Some((3, 9)));
        CastBlocks::park(&cache, 3, 9, fetch().await.unwrap());
        assert!(cache.lock().unwrap().resume((2, 9)).is_none());
        assert!(cache.lock().unwrap().resume((3, 8)).is_none());
        let body = cache.lock().unwrap().resume((3, 9)).unwrap();
        assert_eq!(body.text().await.unwrap(), "3456789");
        assert!(cache.lock().unwrap().resume((3, 9)).is_none());
        let body = fetch().await.unwrap();
        server.await.unwrap();
        tokio::time::pause();
        CastBlocks::park(&cache, 3, 9, body);
        tokio::task::yield_now().await;
        tokio::time::advance(CastBlocks::IDLE + Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert!(cache.lock().unwrap().pending.is_none());
    }

    #[tokio::test]
    async fn adjacent_cast_reads_cross_pages_and_only_fetch_the_missing_suffix() {
        let (mut video, server) = media(vec![(
            "range: bytes=262147-262151",
            "206 Partial Content\r\nContent-Range: bytes 262147-262151/1000000\r\nContent-Length: 5\r\n\r\n56789",
        )]).await;
        video.size = 1_000_000;
        let mut blocks = CastBlocks::default();
        blocks.add(CastBlocks::PAGE - 2, b"01234");
        video.cast = Some(Arc::new(Mutex::new(blocks)));
        let client = video.client.clone();
        let stream = video.listen().await.unwrap();
        for _ in 0..2 {
            let response = client
                .get(stream.url())
                .header(header::RANGE, "bytes=262142-262151")
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.headers()[header::CONTENT_RANGE],
                "bytes 262142-262151/1000000"
            );
            assert_eq!(response.text().await.unwrap(), "0123456789");
        }
        server.await.unwrap();
        assert_eq!(stream.failure(), None);
    }

    #[tokio::test]
    async fn cast_read_reuses_both_index_and_header_without_more_requests() {
        let (mut video, server) = media(vec![
            (
                "range: bytes=0-5",
                "206 Partial Content\r\nContent-Range: bytes 0-5/1000000\r\nContent-Length: 6\r\n\r\nheader",
            ),
            (
                "range: bytes=999995-999999",
                "206 Partial Content\r\nContent-Range: bytes 999995-999999/1000000\r\nContent-Length: 5\r\n\r\nindex",
            ),
        ])
        .await;
        video.size = 1_000_000;
        let client = video.client.clone();
        let stream = video.listen().await.unwrap();
        for (range, expected) in [
            ("bytes=0-5", "header"),
            ("bytes=-5", "index"),
            ("bytes=1-3", "ead"),
            ("bytes=-3", "dex"),
        ] {
            let response = client
                .get(stream.url())
                .header(header::RANGE, range)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.text().await.unwrap(), expected);
        }
        server.await.unwrap();
        assert_eq!(stream.failure(), None);
    }

    #[tokio::test]
    async fn a_warm_probe_continues_at_the_first_missing_byte_and_retries_in_place() {
        let (mut video, server) = media(vec![
            (
                "range: bytes=3-9",
                "206 Partial Content\r\nContent-Range: bytes 3-9/1000000\r\nContent-Length: 7\r\n\r\n345",
            ),
            (
                "range: bytes=6-9",
                "206 Partial Content\r\nContent-Range: bytes 6-9/1000000\r\nContent-Length: 4\r\n\r\n6789",
            ),
        ])
        .await;
        video.size = 1_000_000;
        video.edges.get_mut().unwrap().add(video.size, 0, b"012");
        let client = video.client.clone();
        let stream = video.listen().await.unwrap();
        for _ in 0..2 {
            let response = client
                .get(stream.url())
                .header(header::RANGE, "bytes=1-9")
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.headers()[header::CONTENT_RANGE],
                "bytes 1-9/1000000"
            );
            assert_eq!(response.text().await.unwrap(), "123456789");
        }
        server.await.unwrap();
        assert_eq!(stream.failure(), None);
    }

    #[tokio::test]
    async fn addon_start_uses_one_media_request_for_validation_and_the_first_read() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/movie", listener.local_addr().unwrap())).unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let count = requests.clone();
        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let request = read_head(&mut socket).await.unwrap().unwrap();
                count.fetch_add(1, Ordering::Relaxed);
                let size = 96 * 1024;
                let (start, end) = parse_range(request.range.as_deref(), size)
                    .unwrap()
                    .unwrap_or((0, size - 1));
                let len = end - start + 1;
                // Simulate an upstream round trip, including a split first chunk.
                tokio::time::sleep(Duration::from_millis(80)).await;
                let headers = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{size}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                socket.write_all(&[1; 8]).await.unwrap();
                tokio::task::yield_now().await;
                let _ = socket.write_all(&vec![2; len as usize - 8]).await;
            }
        });
        let client = Client::builder().no_proxy().build().unwrap();
        let start = std::time::Instant::now();
        let stream = DebridStream::from_addon(client.clone(), url, "test.mkv")
            .await
            .unwrap();
        let head = client.head(stream.url()).send().await.unwrap();
        assert_eq!(head.content_length(), Some(0));
        let response = client
            .get(stream.url())
            .header(header::RANGE, "bytes=0-")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        let data = response.bytes().await.unwrap();
        assert_eq!(data.len(), 96 * 1024);
        assert_eq!(&data[..8], &[1; 8]);
        assert!(data[8..].iter().all(|n| *n == 2));
        eprintln!(
            "RD relay: {:?}, {} upstream requests",
            start.elapsed(),
            requests.load(Ordering::Relaxed)
        );
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        server.abort();
    }

    #[tokio::test]
    async fn temporary_cdn_failure_retries_only_the_missing_range() {
        let (source, server) = media(vec![
            ("range: bytes=2-8", "206 Partial Content\r\nContent-Range: bytes 2-8/10\r\nContent-Length: 7\r\n\r\n234"),
            ("range: bytes=5-8", "503 Busy\r\nContent-Length: 0\r\n\r\n"),
            ("range: bytes=5-8", "502 Gateway\r\nContent-Length: 0\r\n\r\n"),
            ("range: bytes=5-8", "206 Partial Content\r\nContent-Range: bytes 5-8/10\r\nContent-Length: 4\r\n\r\n5678"),
        ]).await;
        let client = source.client.clone();
        let stream = source.listen().await.unwrap();
        let response = client
            .get(stream.url())
            .header(header::RANGE, "bytes=2-8")
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "2345678");
        assert_eq!(stream.failure(), None);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn stop_retrying_on_limits_or_after_two_extra_gets() {
        const BUSY: &str = "503 Busy\r\nContent-Length: 0\r\n\r\n";
        const OK: &str = "200 OK\r\nContent-Length: 10\r\n\r\n0123456789";
        for (mut replies, code) in [
            (vec!["429 Limit\r\nContent-Length: 0\r\n\r\n"], "rd_limit"),
            (
                vec!["503 Busy\r\nRetry-After: 6\r\nContent-Length: 0\r\n\r\n"],
                "rd_network",
            ),
            (vec![BUSY; 3], "rd_network"),
        ] {
            replies.push(OK);
            let (mut video, server) = media(
                replies
                    .into_iter()
                    .map(|r| ("range: bytes=0-9", r))
                    .collect(),
            )
            .await;
            assert_eq!(video.probe().await, Err(code));
            // A new explicit request can use the next response.
            assert!(video.probe().await.is_ok());
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn interrupted_range_resumes_at_the_next_byte_without_extending_the_request() {
        let (source, server) = media(vec![
            (
                "range: bytes=2-8",
                "206 Partial Content\r\nContent-Range: bytes 2-8/10\r\nContent-Length: 7\r\n\r\n234",
            ),
            (
                "range: bytes=5-8",
                "206 Partial Content\r\nContent-Range: bytes 5-8/10\r\nContent-Length: 4\r\n\r\n56",
            ),
            (
                "range: bytes=7-8",
                "206 Partial Content\r\nContent-Range: bytes 7-8/10\r\nContent-Length: 2\r\n\r\n78",
            ),
        ])
        .await;
        let client = source.client.clone();
        let stream = source.listen().await.unwrap();
        let response = client
            .get(stream.url())
            .header(header::RANGE, "bytes=2-8")
            .send()
            .await
            .unwrap();
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-8/10");
        assert_eq!(response.text().await.unwrap(), "2345678");
        assert_eq!(stream.failure(), None);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn interrupted_stream_rejects_restarts_at_byte_zero() {
        let (source, server) = media(vec![
            ("get /", "200 OK\r\nContent-Length: 10\r\n\r\n012"),
            (
                "range: bytes=3-9",
                "200 OK\r\nContent-Length: 10\r\n\r\n0123456789",
            ),
        ])
        .await;
        let client = source.client.clone();
        let stream = source.listen().await.unwrap();
        let response = client.get(stream.url()).send().await.unwrap();
        assert!(response.bytes().await.is_err());
        assert_eq!(stream.failure(), Some("rd_range"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn validation_body_can_be_claimed_once_by_a_short_range() {
        let (mut video, server) = media(vec![
            ("range: bytes=0-9", "206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\n\r\n0123456789"),
            ("range: bytes=0-2", "206 Partial Content\r\nContent-Range: bytes 0-2/10\r\nContent-Length: 3\r\n\r\n012"),
        ]).await;
        video.probe().await.unwrap();
        let client = video.client.clone();
        let stream = video.listen().await.unwrap();
        for (range, expected) in [("bytes=0-3", "0123"), ("bytes=0-2", "012")] {
            let response = client
                .get(stream.url())
                .header(header::RANGE, range)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.text().await.unwrap(), expected);
        }
        server.await.unwrap();
    }

    #[tokio::test]
    async fn reject_an_invalid_initial_range() {
        for range in ["bytes 1-9/10", "bytes 0-10/10", "bytes 0-x/10"] {
            let reply = format!(
                "206 Partial Content\r\nContent-Range: {range}\r\nContent-Length: 10\r\n\r\n0123456789"
            );
            let (source, server) = media(vec![("range: bytes=0-", &reply)]).await;
            assert!(matches!(
                DebridStream::from_addon(source.client, source.url, "a.mp4").await,
                Err("rd_range")
            ));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn addon_playback_discovers_size_and_keeps_signed_urls_private() {
        let (source,task)=media(vec![
            ("range: bytes=0-","206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\n\r\n0123456789"),
            ("range: bytes=3-5","206 Partial Content\r\nContent-Range: bytes 3-5/10\r\nContent-Length: 3\r\n\r\n345")
        ]).await;
        let proxy = DebridStream::from_addon(source.client.clone(), source.url, "episode.mkv")
            .await
            .unwrap();
        assert!(!proxy.url().contains("signed") && !proxy.url().contains("private"));
        let body = source
            .client
            .get(proxy.url())
            .header(header::RANGE, "bytes=3-5")
            .send()
            .await
            .unwrap();
        assert_eq!(body.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(body.text().await.unwrap(), "345");
        task.await.unwrap();
    }

    #[tokio::test]
    async fn private_seekable_stream_for_player_and_subtitle_extractor() {
        let (mut media, server) = media(vec![
            ("range: bytes=0-9", "206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\n\r\n0123456789"),
            ("range: bytes=2-5", "206 Partial Content\r\nContent-Range: bytes 2-5/10\r\nContent-Length: 4\r\nSet-Cookie: private\r\n\r\n2345"),
            ("range: bytes=7-9", "403 Forbidden\r\nContent-Length: 0\r\n\r\n"),
        ]).await;
        media.probe().await.unwrap();
        let stream = media.listen().await.unwrap();
        assert!(!stream.url().contains("signed"));
        let client = Client::builder().no_proxy().build().unwrap();
        assert_eq!(
            client
                .get(stream.url().replace("test/", "wrong/"))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        let head = client.head(stream.url()).send().await.unwrap();
        assert_eq!(head.headers()[header::CONTENT_LENGTH], "10");
        assert_eq!(head.headers()[header::CONTENT_TYPE], "video/x-matroska");
        let seek = client
            .get(stream.url())
            .bearer_auth("dummy")
            .header(header::COOKIE, "secret")
            .header(header::RANGE, "bytes=2-5")
            .send()
            .await
            .unwrap();
        assert_eq!(seek.status(), 206);
        assert_eq!(seek.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert!(!seek.headers().contains_key(header::SET_COOKIE));
        assert_eq!(seek.text().await.unwrap(), "2345");
        assert_eq!(
            client
                .get(stream.url())
                .header(header::RANGE, "bytes=10-")
                .send()
                .await
                .unwrap()
                .status(),
            416
        );
        assert_eq!(
            client
                .get(stream.url())
                .header(header::RANGE, "bytes=-3")
                .send()
                .await
                .unwrap()
                .status(),
            502
        );
        assert_eq!(stream.failure(), Some("rd_access"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn expired_during_a_seek_renews_exact_range_and_reuses_location() {
        let (mut original, old_server) = media(vec![(
            "range: bytes=4-6",
            "410 Gone\r\nContent-Length: 0\r\n\r\n",
        )])
        .await;
        let (fresh, new_server) = media(vec![
            ("range: bytes=4-6", "206 Partial Content\r\nContent-Range: bytes 4-6/10\r\nContent-Length: 3\r\n\r\n456"),
            ("range: bytes=7-9", "206 Partial Content\r\nContent-Range: bytes 7-9/10\r\nContent-Length: 3\r\n\r\n789"),
        ]).await;
        original.renewal = Some(Renewal::Redirect(fresh.url.clone()));
        let get = async |range| {
            original
                .request(Some(range))
                .await
                .unwrap()
                .text()
                .await
                .unwrap()
        };
        assert_eq!(get((4, 6)).await, "456");
        assert_eq!(original.latest(), fresh.url);
        assert_eq!(get((7, 9)).await, "789");
        old_server.await.unwrap();
        new_server.await.unwrap();
    }

    #[tokio::test]
    async fn never_splice_another_edition_after_renewal() {
        let (mut original, old_server) = media(vec![(
            "range: bytes=4-6",
            "403 Forbidden\r\nContent-Length: 0\r\n\r\n",
        )])
        .await;
        let (fresh, new_server) = media(vec![(
            "range: bytes=4-6",
            "206 Partial Content\r\nContent-Range: bytes 4-6/99\r\nContent-Length: 3\r\n\r\n456",
        )])
        .await;
        original.renewal = Some(Renewal::Redirect(fresh.url));
        assert_eq!(
            original.request(Some((4, 6))).await.unwrap_err(),
            "rd_range"
        );
        assert_eq!(original.latest(), original.url);
        old_server.await.unwrap();
        new_server.await.unwrap();
    }

    #[tokio::test]
    async fn renewal_rejects_another_header_even_at_the_same_length() {
        let (mut original, old_server) = media(vec![(
            "range: bytes=4-6",
            "410 Gone\r\nContent-Length: 0\r\n\r\n",
        )])
        .await;
        original.signature = b"0123".to_vec();
        let (fresh, new_server) = media(vec![(
            "range: bytes=0-3",
            "206 Partial Content\r\nContent-Range: bytes 0-3/10\r\nContent-Length: 4\r\n\r\nABCD",
        )])
        .await;
        original.renewal = Some(Renewal::Redirect(fresh.url));
        assert_eq!(original.request(Some((4, 6))).await.unwrap_err(), "rd_file");
        assert_eq!(original.latest(), original.url);
        old_server.await.unwrap();
        new_server.await.unwrap();
    }

    include!("../../../../scripts/measure-frame.rs");

    #[tokio::test]
    #[ignore = "scripts/check-stream-clock.py starts the isolated HTTPS fixture"]
    async fn https_rd_episode() {
        let cert = std::fs::read(std::env::var("KINORA_CLOCK_CERT").unwrap()).unwrap();
        let port = std::env::var("KINORA_CLOCK_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let base = Url::parse(&format!("https://127.0.0.1:{port}/")).unwrap();
        let client = Client::builder()
            .https_only(true)
            .no_proxy()
            .add_root_certificate(reqwest::Certificate::from_pem(&cert).unwrap())
            .build()
            .unwrap();
        let (mut reader, _) = media(Vec::new()).await;
        reader.client = client.clone();
        reader.size = std::fs::metadata(std::env::var("KINORA_CAST_CLOCK").unwrap())
            .unwrap()
            .len();
        if std::env::var_os("KINORA_MEASURE_FRAMES").is_some() {
            for (name, limit) in [
                ("RD", 3000),
                ("resume", 4000),
                ("prepared", 2000),
                ("recovery", 5000),
            ] {
                let mut times = vec![];
                for _ in 0..20 {
                    let (mut probe, _) = media(Vec::new()).await;
                    probe.client = client.clone();
                    probe.size = reader.size;
                    probe.url = base.join("new").unwrap();
                    let mut start = std::time::Instant::now();
                    probe.probe().await.unwrap();
                    if name == "recovery" {
                        probe.renewal = Some(Renewal::Redirect(probe.url.clone()));
                        probe.url = base.join("gone").unwrap();
                    }
                    let stream = probe.listen().await.unwrap();
                    if matches!(name, "prepared" | "recovery") {
                        start = std::time::Instant::now();
                    }
                    measure_frame(stream.url(), matches!(name, "resume" | "recovery")).await;
                    if name == "recovery" {
                        assert_eq!(
                            *stream.current.lock().unwrap(),
                            Some(base.join("new").unwrap())
                        );
                    }
                    times.push(start.elapsed().as_millis());
                }
                report_frames(name, times, limit);
            }
        }
        reader.url = base.join("old").unwrap();
        let fresh = base.join("new").unwrap();
        reader.renewal = Some(Renewal::Redirect(fresh.clone()));
        reader.probe().await.unwrap();
        let stream = reader.listen().await.unwrap();
        // Force a real seek beyond the retained prefix. The old link
        // expires after the probe and must be replaced for this read.
        let output = tokio::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-rw_timeout",
                "15000000",
                "-ss",
                "1740",
                "-i",
                stream.url(),
                "-map",
                "0:v",
                "-frames:v",
                "1",
                "-vf",
                "crop=16:16:16:24",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ])
            .kill_on_drop(true)
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success()
                && output.stdout.len() == 256
                && output.stdout.iter().all(|v| *v >= 243)
        );
        assert_eq!(*stream.current.lock().unwrap(), Some(fresh));
        assert!(stream.cast_link().is_none());
        let output = tokio::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-rw_timeout",
                "15000000",
                "-i",
                stream.url(),
                "-t",
                "3600",
                "-map",
                "0:v",
                "-map",
                "0:4",
                "-c",
                "copy",
                "-progress",
                "pipe:1",
                "-f",
                "null",
                "-",
                "-t",
                "3600",
                "-map",
                "0:2",
                "-f",
                "webvtt",
                "pipe:1",
            ])
            .kill_on_drop(true)
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let out = String::from_utf8(output.stdout).unwrap();
        assert!(out.contains("Svenska 29:00"));
        assert!(
            out.lines()
                .filter_map(|line| line.strip_prefix("out_time_us=")?.parse::<i64>().ok())
                .any(|us| us >= 3599900000)
        );

        // A server-side Cast receiver opens a new demuxer at every
        // segment boundary. Count upstream reads separately in the HTTPS
        // fixture, including bytes in flight when an FFmpeg probe closes.
        async fn segment_crc(input: &str, at: i32) -> String {
            let result = tokio::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-xerror",
                    "-rw_timeout",
                    "15000000",
                    "-ss",
                    &at.to_string(),
                    "-i",
                    input,
                    "-t",
                    "4",
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:4",
                    "-c",
                    "copy",
                    "-f",
                    "framecrc",
                    "-",
                ])
                .kill_on_drop(true)
                .output()
                .await
                .unwrap();
            assert!(result.status.success(), "segment at {at}s");
            let packets = String::from_utf8(result.stdout).unwrap();
            assert!(packets.lines().any(|line| line.starts_with("0,")));
            assert!(packets.lines().any(|line| line.starts_with("1,")));
            packets
        }
        let local = std::env::var("KINORA_CAST_CLOCK").unwrap();
        for (path, cache) in [("plain", None), ("segments", Some(CastBlocks::default()))] {
            let chunks =
                DebridStream::open(client.clone(), base.join(path).unwrap(), "clock.mkv", cache)
                    .await
                    .unwrap();
            for at in (1740..1788).step_by(4) {
                let actual = segment_crc(chunks.url(), at).await;
                let expected = segment_crc(&local, at).await;
                assert!(
                    actual == expected,
                    "different packet timestamps or bytes at {at}s ({path})"
                );
            }
        }
    }

    #[tokio::test]
    async fn refreshes_a_rejected_link_once_before_starting() {
        let (mut original, old_server) = media(vec![(
            "range: bytes=0-9",
            "403 Forbidden\r\nContent-Length: 0\r\n\r\n",
        )])
        .await;
        let (fresh, new_server) = media(vec![(
            "range: bytes=0-9",
            "200 OK\r\nContent-Length: 10\r\n\r\n0123456789",
        )])
        .await;
        original
            .check_link(async { Ok(fresh.url.clone()) })
            .await
            .unwrap();
        assert_eq!(original.url, fresh.url);
        old_server.await.unwrap();
        new_server.await.unwrap();
    }

    #[tokio::test]
    async fn reject_unplayable_responses_before_replacing_the_queue() {
        for (reply, code) in [
            ("403 Forbidden\r\nContent-Length: 0\r\n\r\n", "rd_access"),
            ("410 Gone\r\nContent-Length: 0\r\n\r\n", "rd_expired"),
            ("200 OK\r\nContent-Length: 0\r\n\r\n", "rd_content"),
            (
                "200 OK\r\nContent-Type: text/html\r\nContent-Length: 3\r\n\r\nbad",
                "rd_content",
            ),
            (
                "200 OK\r\nContent-Length: 10\r\n\r\n<html>oops",
                "rd_content",
            ),
            (
                "206 Partial Content\r\nContent-Range: bytes 3-5/10\r\nContent-Length: 3\r\n\r\n345",
                "rd_range",
            ),
        ] {
            let (mut media, task) = media(vec![("range: bytes=0-9", reply)]).await;
            assert_eq!(media.probe().await, Err(code));
            task.await.unwrap();
        }
    }
}
