//! BitTorrent streaming for stream plugins.
//!
//! A plugin returns a magnet link or a `.torrent` URL. This starts a librqbit
//! session in the app, picks the requested video file and serves it through a
//! small loopback HTTP server with range requests, so mpv can play it like any
//! other URL. Nothing runs outside Kinora.

mod cached;
mod cast;
pub use cast::{CastStream, CastTorrent};
mod episode;
pub use episode::Episode;
mod offline;
mod readiness;
pub use readiness::Readiness;
mod resume;
mod startup;
#[cfg(test)]
mod startup_tests;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, Session, SessionOptions,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const ADD_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_HEAD: usize = 16 * 1024;
const CHUNK: usize = 128 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum TorrentError {
    #[error("enter a magnet link or a .torrent address")]
    Invalid,
    #[error("the torrent could not be added: {0}")]
    Add(String),
    #[error("the torrent has no playable video file")]
    NoVideo,
    #[error("wrong_episode")]
    WrongEpisode,
    #[error("the torrent stream failed: {0}")]
    Stream(String),
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentRequest {
    /// A `magnet:` URI, a 40-character info hash, or an HTTP(S) `.torrent` URL.
    pub source: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
}

/// Canonical v1 identity shared by local torrents and cloud cache lookups.
pub fn magnet_hash(source: &str) -> Option<String> {
    librqbit::Magnet::parse(source.trim())
        .ok()?
        .as_id20()
        .map(|id| id.as_string())
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentStream {
    pub info_hash: Option<String>,
    pub url: String,
    pub filename: String,
    pub size: u64,
}

#[derive(Clone)]
struct Entry {
    retired: tokio::sync::watch::Sender<bool>,
    prime: tokio::task::AbortHandle,
    resume_hint: bool,
    scene: Arc<std::sync::atomic::AtomicU64>,
    torrent: Arc<librqbit::ManagedTorrent>,
    file_index: usize,
    filename: String,
    size: u64,
}

type Entries = Arc<Mutex<HashMap<u64, Entry>>>;

struct Inner {
    listener: tokio::task::AbortHandle,
    session: Arc<Session>,
    entries: Entries,
    addr: SocketAddr,
    secret: String,
    next_id: std::sync::atomic::AtomicU64,
}

pub struct TorrentService {
    cache_dir: PathBuf,
    cast_only: bool,
    inner: tokio::sync::Mutex<Option<Arc<Inner>>>,
    startup: startup::Startup,
}

impl TorrentService {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            cache_dir,
            cast_only: false,
            inner: tokio::sync::Mutex::new(None),
            startup: Default::default(),
        }
    }

    fn session_options() -> SessionOptions {
        if cfg!(test) {
            return SessionOptions {
                dht: None,
                disable_trackers: true,
                disable_local_service_discovery: true,
                ..Default::default()
            };
        }
        SessionOptions {
            dht: Some(DhtSessionConfig {
                persistence: None,
                ..Default::default()
            }),
            persistence: None,
            ..Default::default()
        }
    }

    async fn inner(&self) -> Result<Arc<Inner>, TorrentError> {
        let mut guard = self.inner.lock().await;
        if let Some(inner) = guard.as_ref() {
            return Ok(Arc::clone(inner));
        }
        tokio::fs::create_dir_all(&self.cache_dir)
            .await
            .map_err(|e| TorrentError::Stream(format!("cache folder: {e}")))?;
        let mut opts = Self::session_options();
        if self.cast_only {
            opts.disable_trackers = true;
            opts.disable_local_service_discovery = true;
            opts.peer_limit = Some(50);
        }
        let session = Session::new_with_opts(self.cache_dir.clone(), opts)
            .await
            .map_err(|e| TorrentError::Stream(format!("{e:#}")))?;
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| TorrentError::Stream(format!("stream server: {e}")))?;
        let addr = listener
            .local_addr()
            .map_err(|e| TorrentError::Stream(e.to_string()))?;
        let secret = random_hex(16);
        let entries: Entries = Arc::new(Mutex::new(HashMap::new()));
        let server_secret = secret.clone();
        let server_entries = Arc::clone(&entries);
        let listener_task = tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = listener.accept().await else {
                    continue;
                };
                if !peer.ip().is_loopback() {
                    continue;
                }
                let secret = server_secret.clone();
                let entries = Arc::clone(&server_entries);
                tokio::spawn(async move {
                    if let Err(e) = serve(sock, &secret, &entries).await {
                        tracing::debug!(error = %e, "torrent stream request ended");
                    }
                });
            }
        });
        let inner = Arc::new(Inner {
            listener: listener_task.abort_handle(),
            session,
            entries,
            addr,
            secret,
            next_id: std::sync::atomic::AtomicU64::new(1),
        });
        *guard = Some(Arc::clone(&inner));
        Ok(inner)
    }

    async fn resolve(
        session: &Arc<Session>,
        source: &str,
        cache: Option<&Self>,
    ) -> Result<startup::Metadata, TorrentError> {
        let bare_hash = source.len() == 40 && source.bytes().all(|b| b.is_ascii_hexdigit());
        let valid = source.starts_with("magnet:")
            || source.starts_with("http://")
            || source.starts_with("https://")
            || bare_hash;
        if !valid {
            return Err(TorrentError::Invalid);
        }
        // The user can reopen a torrent while its metadata is already in
        // memory. Do not wait for peers to list the same files a second time.
        let hash = magnet_hash(source);
        let cached = if let Some(hash) = &hash {
            session.with_torrents(|items| {
                for (_, handle) in items {
                    if !handle.info_hash().as_string().eq_ignore_ascii_case(hash) {
                        continue;
                    }
                    return handle.with_metadata(|m| m.torrent_bytes.clone()).ok();
                }
                None
            })
        } else {
            None
        };
        let cached = match (cached, cache, hash) {
            (None, Some(service), Some(hash)) => service.load_metadata(&hash).await.map(Into::into),
            (other, _, _) => other,
        };
        let source = if bare_hash {
            format!("magnet:?xt=urn:btih:{source}")
        } else {
            source.to_string()
        };
        // The list of files first: only the chosen one is downloaded.
        let listed = tokio::time::timeout(
            ADD_TIMEOUT,
            session.add_torrent(
                cached
                    .map(AddTorrent::from_bytes)
                    .unwrap_or_else(|| AddTorrent::from_url(source)),
                Some(AddTorrentOptions {
                    list_only: true,
                    ..Default::default()
                }),
            ),
        )
        .await
        .map_err(|_| TorrentError::Add("timed out waiting for metadata".into()))?
        .map_err(|e| TorrentError::Add(format!("{e:#}")))?;
        let AddTorrentResponse::ListOnly(listed) = listed else {
            return Err(TorrentError::Add("the torrent did not list files".into()));
        };
        Ok(startup::Metadata::new(listed))
    }

    // Only the metadata is shared. Re-run selection for every episode in a pack.
    async fn list(
        session: &Arc<Session>,
        request: &TorrentRequest,
        cache: Option<&Self>,
    ) -> Result<(Arc<librqbit::ListOnlyResponse>, (usize, String, u64)), TorrentError> {
        let source = startup::metadata_source(request.source.trim());
        let cell = cache
            .map(|service| service.startup.listing(&source))
            .unwrap_or_default();
        let metadata = cell
            .get_or_try_init(|| Self::resolve(session, &source, cache))
            .await?;
        let picked = select_video(&metadata.videos, request).ok_or_else(|| {
            if request.season.is_some() && request.episode.is_some() && !metadata.videos.is_empty()
            {
                TorrentError::WrongEpisode
            } else {
                TorrentError::NoVideo
            }
        })?;
        Ok((metadata.listed.clone(), picked))
    }

    /// Fetch metadata only. Never add a managed torrent or start a video download.
    pub async fn inspect(&self, request: &TorrentRequest) -> Result<String, TorrentError> {
        let (_, (_, filename, _)) = tokio::time::timeout(
            Duration::from_secs(12),
            Self::list(&self.inner().await?.session, request, Some(self)),
        )
        .await
        .map_err(|_| TorrentError::Add("timed out checking torrent format".into()))??;
        Ok(filename)
    }

    /// Open one torrent and return a loopback URL mpv can play.
    pub async fn open(&self, request: &TorrentRequest) -> Result<TorrentStream, TorrentError> {
        self.open_at(request, None).await
    }

    /// The saved position and duration (ms) are hints for peer scheduling only.
    pub async fn open_at(
        &self,
        request: &TorrentRequest,
        progress: Option<(i64, i64)>,
    ) -> Result<TorrentStream, TorrentError> {
        self.open_with_progress(request, std::future::ready(progress))
            .await
    }

    /// The playback database can be read while establishing the torrent.
    pub async fn open_with_progress(
        &self,
        request: &TorrentRequest,
        progress: impl Future<Output = Option<(i64, i64)>>,
    ) -> Result<TorrentStream, TorrentError> {
        let prepare = async {
            let inner = self.inner().await?;
            let (listed, picked) = Self::list(&inner.session, request, Some(self)).await?;
            let info_hash = (!listed.info.info().private).then(|| listed.info_hash.as_string());
            Ok::<_, TorrentError>((inner, listed, picked, info_hash))
        };
        let ((inner, listed, picked, info_hash), progress) =
            tokio::try_join!(prepare, async { Ok(progress.await) })?;
        let (torrent, _registration) = self
            .start(
                &inner.session,
                request,
                &listed,
                (!self.cast_only).then_some(picked.0),
            )
            .await?;
        // Never block the playback URL on a disk write or a peer.
        if let Some(hash) = info_hash.clone() {
            let path = self.cache_dir.clone();
            let bytes = listed.torrent_bytes.clone();
            tokio::spawn(async move {
                Self::cache_metadata(&path, &hash, &bytes).await;
            });
        }
        let handle = torrent.clone();
        let index = picked.0;
        let offset = resume::estimate(picked.2, progress);
        // Cast has no selected files. Activate its reader before exposing
        // the URL, as the first real range request can cancel the hint.
        let cast_reader = if self.cast_only {
            // Register the container header alongside the resume window.
            // Otherwise a probe after the first seek can leave rqbit idle
            // until its next five-second peer poll. Only the seek hint
            // should be cancelled when the real keyframe is requested.
            if offset.is_some() {
                let reader = handle
                    .clone()
                    .stream(index)
                    .await
                    .map_err(|e| TorrentError::Stream(e.to_string()))?;
                let cancel = inner.session.cancellation_token().clone();
                tokio::spawn(async move {
                    let mut header = reader.take(128 * 1024);
                    let mut sink = tokio::io::sink();
                    tokio::select! {
                        _ = cancel.cancelled() => {},
                        _ = tokio::time::timeout(Duration::from_secs(4), tokio::io::copy(&mut header, &mut sink)) => {},
                    }
                });
            }
            Some(startup::demand_reader(&inner.session, &handle, index, offset).await?)
        } else {
            None
        };
        let (retired, mut closed) = tokio::sync::watch::channel(false);
        if self.cast_only {
            // No files are selected for Cast. In the gap between two FFmpeg
            // probes rqbit can mark the torrent finished, disconnect the only
            // seed and strand its in-flight pieces. Park a reader at EOF for
            // the grant lifetime. This keeps the peer without asking for the
            // rest of the file or extending the normal read-ahead window.
            let mut active = handle
                .clone()
                .stream(index)
                .await
                .map_err(|e| TorrentError::Stream(e.to_string()))?;
            active
                .seek(std::io::SeekFrom::End(0))
                .await
                .map_err(|e| TorrentError::Stream(e.to_string()))?;
            tokio::spawn(async move {
                let _ = closed.wait_for(|done| *done).await;
                drop(active);
            });
        }
        let size = picked.2;
        let prime = tokio::spawn(async move {
            let timeout = Duration::from_secs(if offset.is_some() { 4 } else { 8 });
            let prepare = async {
                if let Some(reader) = cast_reader {
                    return startup::prime(handle, index, reader, size).await;
                }
                let mut reader = handle.clone().stream(index).await?;
                if let Some(pos) = offset {
                    reader.seek(std::io::SeekFrom::Start(pos)).await?;
                    // mpv needs the header before it can use the seek index.
                    // Queue all three windows before its first HTTP probe.
                    let header = async {
                        let mut head = handle.clone().stream(index).await?.take(128 * 1024);
                        tokio::io::copy(&mut head, &mut tokio::io::sink()).await?;
                        Ok::<_, anyhow::Error>(())
                    };
                    tokio::try_join!(header, startup::prime(handle.clone(), index, reader, size))?;
                    return Ok(());
                }
                startup::prime(handle, index, reader, size).await
            };
            let _ = tokio::time::timeout(timeout, prepare).await;
        });
        let entry_id = inner
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let filename = picked.1;
        inner
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                entry_id,
                Entry {
                    retired,
                    prime: prime.abort_handle(),
                    resume_hint: offset.is_some(),
                    scene: Arc::new(std::sync::atomic::AtomicU64::new(offset.unwrap_or(0))),
                    torrent,
                    file_index: picked.0,
                    filename: filename.clone(),
                    size,
                },
            );
        let url = format!(
            "http://{}/t/{}/{}/{}/{}",
            inner.addr,
            inner.secret,
            entry_id,
            picked.0,
            percent_encode(&filename)
        );
        Ok(TorrentStream {
            info_hash,
            url,
            filename,
            size,
        })
    }
}

fn valid_extension(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "mp4" | "m4v" | "webm" | "mkv" | "mov" | "ogv" | "avi" | "mpg" | "mpeg" | "ts"
    )
}

fn is_video(name: &str, len: u64) -> bool {
    if len < 50_000 || name.starts_with('.') {
        return false;
    }
    let lower = name.to_lowercase().replace('\\', "/");
    valid_extension(&lower) && !lower.contains("/sample/") && !lower.contains("sample.")
}

/// Stremio specifies a zero-based fileIdx. Encode a single index as
/// the magnet select-only parameter so bookmarks and preloads keep it.
pub fn selected_index(source: &str) -> Option<usize> {
    source
        .strip_prefix("magnet:?")?
        .split('&')
        .find_map(|p| p.strip_prefix("so=")?.parse().ok())
}

pub fn pick_file(
    files: &[(usize, String, u64)],
    request: &TorrentRequest,
) -> Option<(usize, String, u64)> {
    let videos: Vec<_> = files
        .iter()
        .filter(|(_, name, len)| is_video(name, *len))
        .cloned()
        .collect();
    select_video(&videos, request)
}

fn select_video(
    videos: &[(usize, String, u64)],
    request: &TorrentRequest,
) -> Option<(usize, String, u64)> {
    let wanted = request
        .season
        .zip(request.episode)
        .map(|(season, number)| Episode { season, number });
    let compatible = |name: &str| wanted.is_none_or(|ep| ep.matches_filename(name) != Some(false));
    // A pin is exact. Never switch to a different file if the pin is stale.
    if let Some(index) = selected_index(&request.source) {
        return videos
            .iter()
            .find(|(i, name, _)| *i == index && compatible(name))
            .cloned();
    }
    let source = request.source.trim();
    if source.len() == 40
        && source.bytes().all(|b| b.is_ascii_hexdigit())
        && let Some(path) = request.filename.as_deref()
    {
        return videos
            .iter()
            .find(|(_, name, _)| name == path && compatible(name))
            .cloned();
    }
    if videos.len() == 1 {
        return compatible(&videos[0].1).then(|| videos[0].clone());
    }
    let hint = request
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|hint| {
            let base = hint.rsplit(['/', '\\']).next()?;
            videos
                .iter()
                .find(|(_, name, _)| name.eq_ignore_ascii_case(hint))
                .or_else(|| {
                    let mut matching = videos.iter().filter(|(_, name, _)| {
                        name.rsplit(['/', '\\'])
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case(base))
                    });
                    let first = matching.next()?;
                    matching.next().is_none().then_some(first)
                })
        });
    let Some(ep) = wanted else {
        return hint
            .or_else(|| videos.iter().max_by_key(|(_, _, len)| *len))
            .cloned();
    };
    // A shared pack hint can refer to the first episode. Prefer the actual
    // requested episode, even when another filename contains "1.2" or "1-2".
    if let Some(found) = hint
        .into_iter()
        .chain(videos)
        .find(|(_, name, _)| ep.matches_filename(name) == Some(true))
    {
        return Some(found.clone());
    }
    let markers = [
        format!("{}.{}", ep.season, ep.number),
        format!("{}-{}", ep.season, ep.number),
    ];
    hint.into_iter()
        .chain(videos)
        .find(|(_, name, _)| {
            let file = name.rsplit(['/', '\\']).next().unwrap_or_default();
            compatible(file)
                && markers.iter().any(|marker| {
                    file.match_indices(marker).any(|(i, _)| {
                        !file[..i].ends_with(|c: char| c.is_ascii_alphanumeric())
                            && !file[i + marker.len()..]
                                .starts_with(|c: char| c.is_ascii_alphanumeric())
                    })
                })
        })
        .or_else(|| hint.filter(|(_, name, _)| compatible(name)))
        .cloned()
}

fn random_hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).expect("the operating system's random generator works");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn percent_encode(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mkv" | "mk3d" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "ts" | "m2ts" => "video/mp2t",
        _ => "application/octet-stream",
    }
}

fn parse_range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Ok(None);
    };
    let first = spec.split(',').next().unwrap_or("").trim();
    let (a, b) = first.split_once('-').ok_or(())?;
    let range = match (a.trim(), b.trim()) {
        ("", "") => return Err(()),
        ("", n) => {
            let n: u64 = n.parse().map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            (size.saturating_sub(n), size.saturating_sub(1))
        }
        (s, "") => (s.parse().map_err(|_| ())?, size.saturating_sub(1)),
        (s, e) => {
            let s: u64 = s.parse().map_err(|_| ())?;
            let e: u64 = e.parse().map_err(|_| ())?;
            (s, e.min(size.saturating_sub(1)))
        }
    };
    if size == 0 || range.0 >= size || range.0 > range.1 {
        return Err(());
    }
    Ok(Some(range))
}

async fn serve(mut sock: TcpStream, secret: &str, entries: &Entries) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut buf).await?;
        if n == 0 {
            return Ok(());
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > MAX_HEAD {
            return respond(&mut sock, "431 Request Header Fields Too Large").await;
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = text.split("\r\n");
    let mut request = lines.next().unwrap_or("").split(' ');
    let method = request.next().unwrap_or("").to_string();
    let target = request.next().unwrap_or("").to_string();
    let range_header = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.trim().to_string());
    if method != "GET" && method != "HEAD" {
        return respond(&mut sock, "405 Method Not Allowed").await;
    }
    let path = target.split('?').next().unwrap_or("");
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let (Some(&"t"), Some(given), Some(id), Some(idx), Some(name)) = (
        parts.first(),
        parts.get(1),
        parts.get(2),
        parts.get(3),
        parts.get(4),
    ) else {
        return respond(&mut sock, "404 Not Found").await;
    };
    if !same_secret(given, secret) {
        return respond(&mut sock, "404 Not Found").await;
    }
    let (Ok(id), Ok(index)) = (id.parse::<u64>(), idx.parse::<usize>()) else {
        return respond(&mut sock, "404 Not Found").await;
    };
    let entry = entries
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .cloned();
    let Some(Entry {
        torrent,
        file_index,
        filename,
        size,
        retired,
        prime,
        resume_hint,
        scene,
    }) = entry
    else {
        return respond(&mut sock, "404 Not Found").await;
    };
    if file_index != index {
        return respond(&mut sock, "404 Not Found").await;
    }
    let (status, start, end) = match parse_range(range_header.as_deref(), size) {
        Ok(Some((s, e))) => ("206 Partial Content", s, e),
        Ok(None) => ("200 OK", 0, size.saturating_sub(1)),
        Err(()) => {
            sock.write_all(
                format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await?;
            return Ok(());
        }
    };
    let length = if size == 0 { 0 } else { end - start + 1 };
    let mut headers = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nContent-Disposition: inline; filename*=UTF-8''{}\r\nConnection: close\r\n",
        content_type(&filename),
        percent_encode(&filename)
    );
    if status.starts_with("206") {
        headers.push_str(&format!("Content-Range: bytes {start}-{end}/{size}\r\n"));
    }
    headers.push_str("\r\n");
    sock.write_all(headers.as_bytes()).await?;
    if method == "HEAD" || length == 0 || name.is_empty() {
        return Ok(());
    }
    // Retire pending peer reads as well as future requests for this URL.
    // Other URLs can still be using the same season pack.
    let mut stop = retired.subscribe();
    drop(retired);
    let send = async {
        let replace_hint = start >= 256 * 1024 && size - start > 128 * 1024 && resume_hint;
        // The container's real seek beats the proportional hint. Do not
        // mistake the initial header or tail index for the requested scene.
        let track = replace_hint || (!resume_hint && size - start > 128 * 1024);
        if track {
            scene.store(start, std::sync::atomic::Ordering::Relaxed);
        }
        let start = resume::serve_cached(&mut sock, &torrent, file_index, start, end).await?;
        if start > end {
            if replace_hint {
                prime.abort();
            }
            return Ok(());
        }
        let mut stream = torrent
            .stream(file_index)
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        if start > 0 {
            stream.seek(std::io::SeekFrom::Start(start)).await?;
        }
        // Register the real keyframe before dropping the estimate. An empty
        // reader set can disconnect the only seed of a demand-driven Cast.
        if replace_hint {
            prime.abort();
        }
        let mut remaining = end - start + 1;
        let mut buf = vec![0u8; CHUNK];
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            if track {
                scene.store(end + 1 - remaining, std::sync::atomic::Ordering::Relaxed);
            }
            let n = stream.read(&mut buf[..want]).await?;
            if n == 0 {
                break;
            }
            sock.write_all(&buf[..n]).await?;
            remaining -= n as u64;
        }
        Ok(())
    };
    tokio::select! {
        biased;
        _ = stop.wait_for(|done| *done) => Ok(()),
        result = send => result,
    }
}

async fn respond(sock: &mut TcpStream, status: &str) -> std::io::Result<()> {
    sock.write_all(
        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_cache_key_ignores_display_name_and_trackers() {
        assert_eq!(magnet_hash("magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=test&tr=udp://test.invalid").as_deref(), Some("0123456789abcdef0123456789abcdef01234567"));
        assert_eq!(magnet_hash("https://example.org/a.torrent"), None);
    }

    #[test]
    fn replay_requires_the_same_video_path() {
        let files: [(usize, String, u64); 3] = [
            (0, "A/S01E02.mkv".into(), 900_000),
            (1, "B/S01E02.mkv".into(), 700_000),
            (2, "B/notes.txt".into(), 600_000),
        ];
        let mut request = TorrentRequest {
            source: "a".repeat(40),
            filename: Some(files[1].1.clone()),
            season: Some(1),
            episode: Some(2),
        };
        assert_eq!(pick_file(&files, &request).unwrap().0, 1);
        assert!(pick_file(&files[..1], &request).is_none());
        request.episode = Some(3);
        assert!(pick_file(&files, &request).is_none());
        request.episode = Some(2);
        request.filename = Some(files[2].1.clone());
        assert!(pick_file(&files, &request).is_none());
    }

    #[test]
    fn season_pack_matches_episode_before_generic_filename_or_size() {
        let files: [(usize, String, u64); 3] = [
            (0, "Movie.S01E01.2160p.mkv".into(), 900_000),
            (1, "Movie.S01E020.mkv".into(), 700_000),
            (2, "Movie.S01E02.mkv".into(), 600_000),
        ];
        let mut request = TorrentRequest {
            source: String::new(),
            filename: Some(files[0].1.clone()),
            season: Some(1),
            episode: Some(2),
        };
        assert_eq!(pick_file(&files, &request).unwrap().0, 2);
        request.filename = None;
        assert!(pick_file(&files[..2], &request).is_none());
        assert!(pick_file(&files[..1], &request).is_none());
        request.filename = Some(files[0].1.clone());
        assert!(pick_file(&files[..2], &request).is_none());
        request.source = format!("magnet:?xt=urn:btih:{}&so=0", "a".repeat(40));
        assert!(pick_file(&files, &request).is_none());
        request.episode = Some(1);
        assert_eq!(pick_file(&files, &request).unwrap().0, 0);
        request.source.push('9');
        assert!(pick_file(&files, &request).is_none());
    }
}
