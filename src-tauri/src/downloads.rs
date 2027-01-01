//! Offline copies of catalogue streams and Kinora server items.
//! HTTP downloads resume by byte range. Native torrents recheck the pieces
//! in a private staging folder. Only complete files move into place.

pub(crate) mod travel;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use kinora_core::AppPaths;
use kinora_db::{Database, Download, NewDownload, PositionUpdate};
use kinora_network::{ServerClient, Transfer};
use kinora_torrent::{TorrentRequest, TorrentService};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::task::JoinHandle;

use crate::remote::RemoteService;
use crate::{CommandError, CommandResult};

/// How often progress is written to the database while downloading.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct DownloadService {
    policy: Arc<Mutex<travel::Policy>>,
    slot: Arc<tokio::sync::Mutex<()>>,
    wifi_only: Arc<AtomicBool>,
    running: Arc<Mutex<HashMap<i64, JoinHandle<()>>>>,
    // Session-bound links (e.g. signed URLs) must never be persisted.
    temporary: Arc<Mutex<HashMap<i64, String>>>,
}

/// A file name for a title: letters, digits and a few safe characters.
fn safe_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '(' | ')' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "item".into()
    } else {
        trimmed
    }
}

/// The extension of the file the server would stream (its name is the
/// last part of `files[0].path`), else `mkv`.
fn extension_of(detail: &Value) -> String {
    detail["files"][0]["path"]
        .as_str()
        .and_then(|p| p.rsplit(['/', '\\']).next())
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "mkv".into())
}

/// "Show · S01E02" for an episode, the year for a film, else nothing.
fn subtitle_of(detail: &Value) -> Option<String> {
    match detail["kind"].as_str() {
        Some("episode") => {
            let show = detail["parentTitle"].as_str().unwrap_or_default();
            match (
                detail["seasonNumber"].as_i64(),
                detail["episodeNumber"].as_i64(),
            ) {
                (Some(s), Some(e)) => Some(format!("{show} · S{s:02}E{e:02}")),
                _ => Some(show.to_string()),
            }
        }
        Some("track") => detail["parentTitle"].as_str().map(String::from),
        _ => detail["year"].as_i64().map(|y| y.to_string()),
    }
}

fn part_of(file: &Path) -> PathBuf {
    let mut p = file.as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}

#[tauri::command]
pub fn wifi_downloads(
    state: tauri::State<'_, crate::AppState>,
    downloads: tauri::State<'_, DownloadService>,
    enabled: Option<bool>,
) -> CommandResult<bool> {
    if let Some(value) = enabled {
        std::fs::write(
            state.paths.root().join("wifi-downloads"),
            if value { "1" } else { "0" },
        )
        .map_err(|e| CommandError::Internal(e.to_string()))?;
        downloads.wifi_only.store(value, Ordering::Relaxed);
    }
    Ok(downloads.wifi_only.load(Ordering::Relaxed))
}

#[tauri::command]
pub fn preload_wifi() -> bool {
    connected()
}

#[tauri::command]
pub fn download_space(state: tauri::State<'_, crate::AppState>) -> Option<u64> {
    let dir = state.paths.root();
    #[cfg(unix)]
    if let Ok(fs) = rustix::fs::statvfs(dir)
        && fs.f_frsize != 0
        && fs.f_blocks != 0
    {
        return Some(fs.f_bavail.saturating_mul(fs.f_frsize));
    }
    #[cfg(windows)]
    return windows_available(dir);
    #[cfg(not(windows))]
    None
}

fn connected() -> bool {
    #[cfg(target_os = "android")]
    return crate::android::wifi_connected();
    #[cfg(not(target_os = "android"))]
    true
}

impl DownloadService {
    /// A signed URL exists only in memory. Never substitute another file
    /// for the bytes of a partial download when restarting.
    pub async fn restart(
        &self,
        db: &Database,
        paths: &AppPaths,
        remote: &RemoteService,
    ) -> CommandResult<()> {
        for d in db.list_downloads().await?.into_iter().rev() {
            if !matches!(d.status.as_str(), "queued" | "downloading") {
                continue;
            }
            let id = d.id;
            let result = if d.stream_location.is_some() {
                self.resume_stream(db, paths, d, None).await
            } else {
                self.resume(db, paths, remote, id).await
            };
            if result.is_err() {
                db.set_download_status(id, "paused", None).await?;
            }
        }
        Ok(())
    }

    pub fn for_profile(paths: &AppPaths) -> Self {
        let saved =
            std::fs::read_to_string(paths.root().join("wifi-downloads")).is_ok_and(|s| s == "1");
        Self {
            policy: Arc::new(Mutex::new(travel::Policy::load(paths))),
            wifi_only: Arc::new(AtomicBool::new(saved)),
            ..Self::default()
        }
    }
    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<i64, JoinHandle<()>>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_running(&self, id: i64) -> bool {
        self.running().contains_key(&id)
    }

    /// Start downloading an item of a server.
    pub async fn add(
        &self,
        db: &Database,
        paths: &AppPaths,
        remote: &RemoteService,
        server_id: i64,
        item_id: i64,
        max_height: Option<u32>,
    ) -> CommandResult<Download> {
        if max_height.is_some_and(|h| !(144..=4320).contains(&h)) {
            return Err(CommandError::Invalid(
                "choose a height between 144 and 4320".into(),
            ));
        }
        let detail = remote.item(db, paths, server_id, item_id).await?;
        let kind = detail["kind"].as_str().unwrap_or("video").to_string();
        if !matches!(kind.as_str(), "movie" | "episode" | "track" | "video") {
            return Err(CommandError::Invalid(
                "only films, episodes, tracks and videos can be downloaded".into(),
            ));
        }
        let title = detail["title"].as_str().unwrap_or("Untitled").to_string();
        // A smaller copy is remuxed into MP4 from the server's HLS stream.
        let path = match max_height {
            Some(h) => format!(
                "downloads/{server_id}/{item_id}-{}-{h}p.mp4",
                safe_name(&title)
            ),
            None => format!(
                "downloads/{server_id}/{item_id}-{}.{}",
                safe_name(&title),
                extension_of(&detail)
            ),
        };
        // Keep the poster with the copy: the server's image cache is
        // refreshed and may be cleared.
        let poster = match detail["poster"].as_str() {
            Some(p) => {
                let target = format!("downloads/{server_id}/{item_id}-poster");
                let from = paths.root().join(p);
                let to = paths.root().join(&target);
                std::fs::create_dir_all(paths.downloads().join(server_id.to_string()))
                    .map_err(|e| CommandError::Internal(e.to_string()))?;
                std::fs::copy(&from, &to).ok().map(|_| target)
            }
            None => None,
        };
        let subtitle = subtitle_of(&detail);
        let d = db
            .add_download(&NewDownload {
                server_id,
                item_id,
                title: &title,
                subtitle: subtitle.as_deref(),
                kind: &kind,
                poster: poster.as_deref(),
                path: &path,
                max_height: max_height.map(i64::from),
            })
            .await?;
        self.resume(db, paths, remote, d.id).await
    }

    /// Start (or continue) a download that is not running.
    pub async fn resume(
        &self,
        db: &Database,
        paths: &AppPaths,
        remote: &RemoteService,
        id: i64,
    ) -> CommandResult<Download> {
        let d = db.get_download(id).await?;
        if d.status == "done" || self.is_running(id) {
            return Ok(d);
        }
        let server = db.get_remote_server(d.server_id).await?;
        let (client, token) = remote.access(&server)?;
        db.set_download_status(id, "downloading", None).await?;
        let job = Job {
            db: db.clone(),
            file: paths.root().join(&d.path),
            client,
            base: server.url.clone(),
            token,
            item: d.item_id,
            id,
            max_height: d.max_height,
        };
        let job = Arc::new(job);
        self.launch(db, id, move || {
            let job = job.clone();
            async move { job.run().await }
        });
        Ok(db.get_download(id).await?)
    }

    pub async fn resume_stream(
        &self,
        db: &Database,
        paths: &AppPaths,
        d: Download,
        current: Option<String>,
    ) -> CommandResult<Download> {
        let id = d.id;
        if d.status == "done" || self.is_running(id) {
            return Ok(d);
        }
        let source = if let Some(source) = d.stream_source {
            source
        } else {
            let mut temporary = self.temporary.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(url) = current {
                temporary.insert(id, url);
            }
            temporary.get(&id).cloned().ok_or_else(|| CommandError::Invalid(
                "This temporary link expired. Remove the partial download and select a fresh source.".into()
            ))?
        };
        let policy = self.policy.clone();
        let torrent = d.stream_kind.as_deref() == Some("torrent");
        let file = paths.root().join(&d.path);
        let database = db.clone();
        db.set_download_status(id, "downloading", None).await?;
        self.launch(db, id, move || {
            let (database, source, file) = (database.clone(), source.clone(), file.clone());
            let location = d.stream_location.clone();
            let filename = d.stream_filename.clone();
            let policy = policy.clone();
            async move {
                // All jobs share a single transfer slot. Check the real size
                // after acquiring it, so another completed file counts too.
                let budget = if d.travel {
                    let copies = database.list_downloads().await.map_err(|e| e.to_string())?;
                    Some(
                        policy
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remaining(&copies, id),
                    )
                } else {
                    None
                };
                // Use the same episode identity as online playback on every retry.
                let episode = location
                    .as_deref()
                    .and_then(kinora_torrent::Episode::from_location);
                if torrent && (source.starts_with("magnet:?") || source.starts_with("https://")) {
                    let request = TorrentRequest {
                        source,
                        filename,
                        season: episode.map(|e| e.season),
                        episode: episode.map(|e| e.number),
                    };
                    let part = part_of(&file);
                    let ready =
                        TorrentService::download(&request, &part, budget, |received, size| {
                            database.set_download_progress(id, received as i64, Some(size as i64))
                        })
                        .await
                        .map_err(|e| match e {
                            kinora_torrent::TorrentError::Stream(msg)
                                if msg == "travel storage limit" =>
                            {
                                msg
                            }
                            _ => "Could not download the torrent".to_owned(),
                        })?;
                    tokio::fs::rename(ready, file)
                        .await
                        .map_err(|e| e.to_string())?;
                    let _ = tokio::fs::remove_dir_all(part).await;
                    return Ok(());
                }
                if episode.is_some_and(|e| e.matches_url(&source) == Some(false)) {
                    return Err(
                        "The file is for a different episode. Choose another source.".into(),
                    );
                }
                let have = partial_size(&file).await?;
                let transfer = ServerClient::stream_transfer(&source, have, torrent)
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(max) = budget
                    && transfer.total.is_none_or(|n| n > max)
                {
                    return Err("travel storage limit".into());
                }
                write_transfer(&database, id, &file, have, transfer).await
            }
        });
        Ok(db.get_download(id).await?)
    }

    fn launch<F: Future<Output = Result<(), String>> + Send + 'static>(
        &self,
        db: &Database,
        id: i64,
        task: impl Fn() -> F + Send + 'static,
    ) {
        self.launch_on(db, id, task, connected);
    }

    fn launch_on<F: Future<Output = Result<(), String>> + Send + 'static>(
        &self,
        db: &Database,
        id: i64,
        task: impl Fn() -> F + Send + 'static,
        connected: impl Fn() -> bool + Send + Sync + 'static,
    ) {
        let db = db.clone();
        let slot = self.slot.clone();
        let wifi_only = self.wifi_only.clone();
        let policy = self.policy.clone();
        let temporary = self.temporary.clone();
        let running = self.running.clone();
        // Hold the lock while spawning, so the task cannot finish and
        // remove itself before it is recorded.
        {
            let mut guard = self.running();
            if guard.contains_key(&id) {
                return;
            }
            let handle = tokio::spawn(async move {
                let Ok(copy) = db.get_download(id).await else {
                    running
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&id);
                    return;
                };
                let wait = || {
                    (wifi_only.load(Ordering::Relaxed) && !connected())
                        || (copy.travel
                            && policy.lock().unwrap_or_else(|e| e.into_inner()).waiting())
                };
                let result = loop {
                    if wait() {
                        let _ = db.set_download_status(id, "queued", None).await;
                        while wait() {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                        }
                        let _ = db.set_download_status(id, "downloading", None).await;
                    }
                    let _permit = match slot.try_lock() {
                        Ok(permit) => permit,
                        Err(_) => {
                            let _ = db.set_download_status(id, "queued", None).await;
                            let permit = slot.lock().await;
                            let _ = db.set_download_status(id, "downloading", None).await;
                            permit
                        }
                    };
                    if wait() {
                        continue;
                    }
                    // Dropping a transfer leaves its partial file intact. The
                    // next attempt reopens it at the actual byte offset.
                    let disconnected = async {
                        loop {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            if wait() {
                                break;
                            }
                        }
                    };
                    tokio::select! {
                        biased;
                        result=task()=>if result.is_ok() || !wait(){break result},
                        ()=disconnected=>{}
                    }
                };
                match &result {
                    Ok(()) => {
                        temporary
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&id);
                        let _ = db.set_download_status(id, "done", None).await;
                    }
                    Err(e) => {
                        tracing::warn!(download = id, error = %e, "download failed");
                        let _ = db.set_download_status(id, "failed", Some(e)).await;
                    }
                }
                running
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            });
            guard.insert(id, handle);
        }
    }

    // Wait for the worker to release its files and cancel the peer session
    // before inspecting or removing its staging area.
    async fn stop(&self, id: i64) {
        let handle = self.running().remove(&id);
        if let Some(handle) = handle {
            handle.abort();
            let _ = handle.await;
        }
    }

    /// Stop a running download; it continues from where it stopped.
    pub async fn pause(&self, db: &Database, paths: &AppPaths, id: i64) -> CommandResult<Download> {
        let d = db.get_download(id).await?;
        self.stop(id).await;
        if d.status != "done" {
            let file = paths.root().join(&d.path);
            if file.is_file() {
                // A pause may coincide with the final rename.
                db.set_download_status(id, "done", None).await?;
                return Ok(db.get_download(id).await?);
            }
            let have = std::fs::metadata(part_of(&file))
                .map(|m| {
                    if m.is_dir() {
                        d.received_bytes
                    } else {
                        m.len() as i64
                    }
                })
                .unwrap_or(0);
            db.set_download_progress(id, have, None).await?;
            db.set_download_status(id, "paused", None).await?;
        }
        Ok(db.get_download(id).await?)
    }

    /// Stop it if running and delete the copy.
    pub async fn remove(&self, db: &Database, paths: &AppPaths, id: i64) -> CommandResult<()> {
        let d = db.remove_download(id).await?;
        self.stop(id).await;
        self.temporary
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        let file = paths.root().join(&d.path);
        if d.stream_kind.as_deref() == Some("torrent") && part_of(&file).is_dir() {
            let _ = tokio::fs::remove_dir_all(part_of(&file)).await;
        }
        for f in [part_of(&file), file] {
            let _ = std::fs::remove_file(f);
        }
        if let Some(p) = d.poster {
            let _ = std::fs::remove_file(paths.root().join(p));
        }
        Ok(())
    }

    /// Stop and delete every download of a server (before it is removed).
    pub async fn remove_server(
        &self,
        db: &Database,
        paths: &AppPaths,
        server_id: i64,
    ) -> CommandResult<()> {
        for d in db.downloads_of_server(server_id).await? {
            self.remove(db, paths, d.id).await?;
        }
        let _ = std::fs::remove_dir_all(paths.downloads().join(server_id.to_string()));
        Ok(())
    }

    /// The local file of a finished download, with the server's resume
    /// point copied in when the server answers quickly.
    pub async fn playable(
        &self,
        db: &Database,
        paths: &AppPaths,
        remote: &RemoteService,
        id: i64,
    ) -> CommandResult<(String, String)> {
        let d = db.get_download(id).await?;
        if d.status != "done" {
            return Err(CommandError::Invalid(format!(
                "{} has not finished downloading",
                d.title
            )));
        }
        let file = kinora_core::paths::canonical(&paths.root().join(&d.path)).map_err(|_| {
            CommandError::NotFound(format!("the downloaded copy of {} is missing", d.title))
        })?;
        let location = file.display().to_string();
        if d.stream_location.is_some() {
            return Ok((location, d.title));
        }
        let server_position = tokio::time::timeout(
            Duration::from_secs(3),
            remote.item(db, paths, d.server_id, d.item_id),
        )
        .await;
        if let Ok(Ok(detail)) = server_position {
            match detail["positionMs"].as_i64().filter(|ms| *ms > 0) {
                Some(ms) => {
                    db.save_position(&PositionUpdate {
                        location: &location,
                        file_id: None,
                        position_ms: ms,
                        duration_ms: detail["runtimeMs"].as_i64(),
                        audio_track: None,
                        subtitle_track: None,
                        subtitle_delay_ms: 0,
                        audio_delay_ms: 0,
                    })
                    .await?;
                }
                None => db.clear_position(&location).await?,
            }
        }
        Ok((location, d.title))
    }
}

struct Job {
    db: Database,
    file: PathBuf,
    client: ServerClient,
    base: String,
    token: String,
    item: i64,
    id: i64,
    max_height: Option<i64>,
}

/// A segment name the server may list: letters, digits, `.`, `_`, `-`.
fn segment_name(line: &str) -> Option<&str> {
    let ok = !line.is_empty()
        && line.len() <= 64
        && !line.starts_with('.')
        && line
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then_some(line)
}

/// The segments of an HLS media playlist with their durations, and
/// whether it is complete.
fn parse_playlist(text: &str) -> (Vec<(String, f64)>, bool) {
    let mut out = Vec::new();
    let mut duration = None;
    let mut complete = false;
    for line in text.lines().map(str::trim) {
        if let Some(d) = line.strip_prefix("#EXTINF:") {
            duration = d.split(',').next().and_then(|d| d.parse::<f64>().ok());
        } else if line == "#EXT-X-ENDLIST" {
            complete = true;
        } else if !line.starts_with('#')
            && let Some(name) = segment_name(line)
        {
            out.push((name.to_string(), duration.take().unwrap_or(0.0)));
        }
    }
    (out, complete)
}

async fn partial_size(file: &Path) -> Result<u64, String> {
    let part = part_of(file);
    if let Some(dir) = file.parent() {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| e.to_string())?;
    }
    let have = tokio::fs::metadata(&part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    Ok(have)
}

#[cfg(windows)]
fn windows_available(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: NUL-terminated native path, writable u64 and two optional outputs.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            dir.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

fn check_space(available: u64, have: u64, total: u64) -> Result<(), String> {
    let required = total.saturating_sub(have);
    if required > available {
        let missing = (required - available).div_ceil(1024 * 1024);
        return Err(format!(
            "Not enough free space. Free at least {missing} MiB and resume the download."
        ));
    }
    Ok(())
}

async fn write_transfer(
    db: &Database,
    id: i64,
    file: &Path,
    have: u64,
    mut t: Transfer,
) -> Result<(), String> {
    let part = part_of(file);
    // Check before truncating a partial file if the source ignores Range.
    // Unknown totals and unsupported filesystems still use normal write errors.
    #[cfg(unix)]
    if let Some(total) = t.total
        && let Some(parent) = file.parent()
        && let Ok(fs) = rustix::fs::statvfs(parent)
        && fs.f_frsize != 0
        && fs.f_blocks != 0
    {
        check_space(fs.f_bavail.saturating_mul(fs.f_frsize), have, total)?;
    }
    #[cfg(windows)]
    if let Some(total) = t.total
        && let Some(available) = file.parent().and_then(windows_available)
    {
        check_space(available, have, total)?;
    }
    let mut received = if t.resumed { have } else { 0 };
    let mut out = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(t.resumed)
        .truncate(!t.resumed)
        .open(&part)
        .await
        .map_err(|e| e.to_string())?;
    let total = t.total.map(|n| n as i64);
    let _ = db.set_download_progress(id, received as i64, total).await;
    // The server must send exactly the body its `Content-Range` names,
    // and stop at the size it announced. A broken answer never becomes
    // a finished copy: the bytes that did arrive are kept to resume.
    let expected_end = t.expected.map(|n| received.saturating_add(n));
    let limit = expected_end.or(t.total);
    let mut last = Instant::now();
    let body = loop {
        let chunk = match t.response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error.without_url().to_string()),
        };
        // A network read can straddle the end of the announced range.
        // Keep the entire valid prefix, regardless of TCP packet boundaries.
        let size = chunk.len() as u64;
        let keep = limit.map_or(size, |end| end.saturating_sub(received).min(size));
        out.write_all(&chunk[..keep as usize])
            .await
            .map_err(|e| e.to_string())?;
        received += keep;
        if keep != size {
            break Err("the server sent more bytes than it announced".into());
        }
        if last.elapsed() >= PROGRESS_EVERY {
            last = Instant::now();
            let _ = db.set_download_progress(id, received as i64, None).await;
        }
    };
    // Finish pending writes before making failure visible to a new attempt.
    out.flush().await.map_err(|e| e.to_string())?;
    out.sync_all().await.map_err(|e| e.to_string())?;
    drop(out);
    let _ = db.set_download_progress(id, received as i64, None).await;
    body?;
    if let Some(end) = expected_end
        && received != end
    {
        return Err(format!(
            "the server sent {} of the {} bytes it announced; resume to fetch the rest",
            received.saturating_sub(have),
            end.saturating_sub(have)
        ));
    }
    if let Some(total) = t.total
        && received != total
    {
        return Err(format!(
            "the server sent {received} of {total} bytes; resume to fetch the rest"
        ));
    }
    if received == 0 {
        return Err("empty file".into());
    }
    tokio::fs::rename(&part, file)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

impl Job {
    async fn run(&self) -> Result<(), String> {
        if let Some(h) = self.max_height {
            return self.run_transcoded(h).await;
        }
        let have = partial_size(&self.file).await?;
        let t = self
            .client
            .transfer(
                &self.base,
                &self.token,
                &format!("/api/items/{}/stream", self.item),
                have,
            )
            .await
            .map_err(|e| e.to_string())?;
        write_transfer(&self.db, self.id, &self.file, have, t).await
    }

    /// A smaller copy: the server encodes an HLS stream; its playlist and
    /// segments are fetched here (the token stays in this process, never
    /// on a command line) and fed to a local ffmpeg that remuxes them into
    /// MP4. Starts over when resumed.
    async fn run_transcoded(&self, height: i64) -> Result<(), String> {
        use std::process::Stdio;
        let part = part_of(&self.file);
        if let Some(dir) = self.file.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|e| e.to_string())?;
        }
        let _ = tokio::fs::remove_file(&part).await;
        let runtime_ms = self
            .client
            .get(
                &self.base,
                &self.token,
                &format!("/api/items/{}", self.item),
            )
            .await
            .ok()
            .and_then(|d| d["runtimeMs"].as_i64())
            .filter(|ms| *ms > 0);
        let session = self
            .client
            .post(
                &self.base,
                &self.token,
                &format!("/api/items/{}/transcode", self.item),
                &serde_json::json!({ "maxHeight": height }),
            )
            .await
            .map_err(|e| e.to_string())?;
        let (Some(playlist), Some(sid)) =
            (session["playlist"].as_str(), session["session"].as_str())
        else {
            return Err("the server did not start a transcode".into());
        };
        let dir = playlist.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        let stop = format!("/api/transcode/{sid}");

        let mut ffmpeg = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"));
        ffmpeg
            .args([
                "-v", "error", "-y", "-f", "mpegts", "-i", "pipe:0", "-map", "0", "-c", "copy",
            ])
            .args(["-movflags", "+faststart", "-f", "mp4"])
            .arg(&part)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut ffmpeg = kinora_media::spawn(&mut ffmpeg)
            .map_err(|e| format!("ffmpeg could not be started: {e}"))?;
        let mut input = ffmpeg.stdin.take().expect("stdin is piped");

        let result: Result<(), String> = async {
            let mut fetched = 0usize;
            let mut seconds = 0.0f64;
            let mut written = 0i64;
            let mut idle = Instant::now();
            loop {
                let text = self
                    .client
                    .get_text(&self.base, &self.token, playlist)
                    .await
                    .map_err(|e| e.to_string())?;
                let (segments, complete) = parse_playlist(&text);
                let fresh = segments.len() > fetched;
                for (name, duration) in segments.iter().skip(fetched) {
                    let mut t = self
                        .client
                        .transfer(&self.base, &self.token, &format!("{dir}/{name}"), 0)
                        .await
                        .map_err(|e| e.to_string())?;
                    while let Some(chunk) = t
                        .response
                        .chunk()
                        .await
                        .map_err(|e| e.without_url().to_string())?
                    {
                        input
                            .write_all(&chunk)
                            .await
                            .map_err(|e| format!("ffmpeg stopped: {e}"))?;
                        written += chunk.len() as i64;
                    }
                    fetched += 1;
                    seconds += duration;
                    let fraction = runtime_ms.map_or(0.0, |ms| seconds * 1000.0 / ms as f64);
                    let _ = self
                        .db
                        .set_download_fraction(self.id, fraction.min(0.99), written)
                        .await;
                }
                if complete && fetched >= segments.len() {
                    return Ok(());
                }
                if fresh {
                    idle = Instant::now();
                } else if idle.elapsed() > Duration::from_secs(120) {
                    return Err("the server stopped sending the stream".into());
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        .await;
        drop(input);
        // The session is ended either way, so it does not keep encoding.
        let _ = self.client.delete(&self.base, &self.token, &stop).await;
        result?;
        let out = ffmpeg.wait_with_output().await.map_err(|e| e.to_string())?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "ffmpeg could not write the copy: {}",
                err.lines().last().unwrap_or("unknown error")
            ));
        }
        let size = tokio::fs::metadata(&part)
            .await
            .map(|m| m.len() as i64)
            .map_err(|e| e.to_string())?;
        let _ = self
            .db
            .set_download_progress(self.id, size, Some(size))
            .await;
        let _ = self.db.set_download_fraction(self.id, 1.0, size).await;
        tokio::fs::rename(&part, &self.file)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn windows_reports_available_space_in_a_unicode_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Hämtade filmer");
        std::fs::create_dir(&path).unwrap();
        assert!(super::windows_available(&path).is_some());
    }

    #[test]
    fn download_space_counts_the_existing_partial_file_once() {
        assert!(super::check_space(100, 400, 500).is_ok());
        assert!(super::check_space(0, 500, 300).is_ok());
        assert!(
            super::check_space(99, 400, 500)
                .unwrap_err()
                .contains("1 MiB")
        );
        assert!(super::check_space(0, 0, u64::MAX).is_err());
    }

    use super::*;

    /// A real server with one 3 MB "film"; returns the server's address,
    /// database, item and the film's bytes.
    async fn server(dir: &Path) -> (String, Database, i64, Vec<u8>) {
        use kinora_core::LibraryKind;
        use kinora_db::{FileRecord, ItemPlacement};
        use kinora_server::{AppState, auth};
        let paths = AppPaths::at(dir.join("server"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        let media = dir.join("media");
        std::fs::create_dir_all(&media).unwrap();
        let film: Vec<u8> = (0..3_000_000u32).map(|i| (i % 253) as u8).collect();
        let path = media.join("Heat (1995).mp4");
        std::fs::write(&path, &film).unwrap();
        let lib = db
            .create_library("Films", LibraryKind::Movies)
            .await
            .unwrap()
            .id;
        let file = db
            .upsert_file(&FileRecord {
                library_id: lib,
                path: path.to_str().unwrap().into(),
                size_bytes: film.len() as i64,
                modified_at: 1,
                kind: "video".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let item = db
            .place_file(
                lib,
                file,
                &ItemPlacement::Movie {
                    title: "Heat".into(),
                    year: Some(1995),
                },
            )
            .await
            .unwrap();
        std::fs::create_dir_all(paths.artwork_cache()).unwrap();
        std::fs::write(paths.artwork_cache().join("p.jpg"), b"poster").unwrap();
        sqlx::query("INSERT INTO artwork (item_id, kind, source, local_path, is_selected) VALUES (?, 'poster', 'local', 'cache/artwork/p.jpg', 1)")
            .bind(item)
            .execute(db.pool())
            .await
            .unwrap();
        db.create_user("Ada", &auth::hash_password("ada password").unwrap(), false)
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        tokio::spawn(kinora_server::serve(
            Arc::new(AppState::new(db.clone(), paths, 1)),
            listener,
            std::future::pending(),
        ));
        (addr, db, item, film)
    }

    async fn finished(db: &Database, id: i64) -> Download {
        for _ in 0..200 {
            let d = db.get_download(id).await.unwrap();
            if d.status != "downloading" {
                return d;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the download did not finish");
    }

    /// Start a server whose answers are `(head, body, pieces)`: the raw
    /// status line and headers, the body bytes, and how many pieces the
    /// body is written in (with a short pause between, so a test can see
    /// the `.part` file mid-answer). Returns its URL and the `Range`
    /// headers it was asked with, in order.
    async fn answers(
        replies: Vec<(String, Vec<u8>, usize)>,
    ) -> (String, Arc<Mutex<Vec<Option<String>>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let seen = ranges.clone();
        tokio::spawn(async move {
            for (head, body, pieces) in replies {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&request);
                let range = text.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("range")
                        .then(|| value.trim().to_string())
                });
                seen.lock().unwrap().push(range);
                let _ = sock.write_all(head.as_bytes()).await;
                let size = body.len().div_ceil(pieces.max(1));
                for piece in body.chunks(size.max(1)) {
                    if sock.write_all(piece).await.is_err() {
                        break;
                    }
                    let _ = sock.flush().await;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                let _ = sock.shutdown().await;
            }
        });
        (url, ranges)
    }

    /// An app database with one saved server, its token in a memory
    /// keychain, and an empty download of item 7.
    async fn download_of(
        dir: &Path,
        url: &str,
        part: Option<&[u8]>,
    ) -> (Database, AppPaths, RemoteService, Download) {
        use kinora_network::{CredentialStore, MemoryStore};
        let paths = AppPaths::at(dir.join("app"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        let store = Arc::new(MemoryStore::default());
        store.set("ref", "token").unwrap();
        let remote = RemoteService::with_store(store);
        let server = db
            .add_remote_server("Studio", url, "Ada", "ref")
            .await
            .unwrap();
        let path = format!("downloads/{}/7-Film.mkv", server.id);
        let d = db
            .add_download(&NewDownload {
                server_id: server.id,
                item_id: 7,
                title: "Film",
                subtitle: None,
                kind: "movie",
                poster: None,
                path: &path,
                max_height: None,
            })
            .await
            .unwrap();
        if let Some(bytes) = part {
            let file = paths.root().join(&d.path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(part_of(&file), bytes).unwrap();
            db.set_download_status(d.id, "paused", None).await.unwrap();
        }
        (db, paths, remote, d)
    }

    #[tokio::test]
    async fn wifi_queue_waits_and_recovers_after_a_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, _, d) = download_of(dir.path(), "https://example.test", None).await;
        std::fs::write(paths.root().join("wifi-downloads"), "1").unwrap();
        let service = DownloadService::for_profile(&paths);
        let wifi = Arc::new(AtomicBool::new(false));
        let network = wifi.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let first = AtomicBool::new(true);
        service.launch_on(
            &db,
            d.id,
            move || {
                let tx = tx.clone();
                let block = first.swap(false, Ordering::Relaxed);
                async move {
                    tx.send(block).unwrap();
                    if block {
                        std::future::pending::<()>().await;
                    }
                    Ok(())
                }
            },
            move || network.load(Ordering::Relaxed),
        );
        let wait_for = |status: &'static str| {
            let db = db.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(8), async {
                    while db.get_download(d.id).await.unwrap().status != status {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                })
                .await
                .unwrap()
            }
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        wait_for("queued").await;
        assert!(rx.try_recv().is_err());
        wifi.store(true, Ordering::Relaxed);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(7), rx.recv())
                .await
                .unwrap(),
            Some(true)
        );
        wifi.store(false, Ordering::Relaxed);
        wait_for("queued").await;
        wifi.store(true, Ordering::Relaxed);
        wait_for("done").await;
        assert!(!rx.try_recv().unwrap());
    }

    #[tokio::test]
    async fn pausing_the_first_transfer_releases_the_next_queued_episode() {
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, _, first) = download_of(dir.path(), "https://example.test", None).await;
        let next = db
            .add_stream_download(&kinora_db::SavedStream {
                location: "kinora-stream://v1/demo/series/42/1/2".into(),
                title: "Series · S01E02".into(),
                year: None,
                poster: None,
                kind: "direct".into(),
                quality: "720p".into(),
                filename: "next.mp4".into(),
                source: Some("https://example.test/next.mp4".into()),
            })
            .await
            .unwrap();
        let service = DownloadService::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let started = tx.clone();
        service.launch(&db, first.id, move || {
            started.send(1).unwrap();
            std::future::pending()
        });
        assert_eq!(rx.recv().await, Some(1));
        db.set_download_status(next.id, "downloading", None)
            .await
            .unwrap();
        service.launch(&db, next.id, move || {
            tx.send(2).unwrap();
            std::future::ready(Ok(()))
        });
        assert_eq!(finished(&db, next.id).await.status, "queued");
        assert!(rx.try_recv().is_err());
        service.pause(&db, &paths, first.id).await.unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), rx.recv())
                .await
                .unwrap(),
            Some(2)
        );
        assert_eq!(finished(&db, next.id).await.status, "done");
        assert_eq!(db.get_download(first.id).await.unwrap().status, "paused");
    }

    #[tokio::test]
    async fn restart_continues_the_partial_file_but_leaves_manual_pauses_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (url, ranges) = answers(vec![(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\n".into(),
            b"def".to_vec(), 1
        )]).await;
        let (db, paths, remote, d) = download_of(dir.path(), &url, Some(b"abc")).await;
        let service = DownloadService::default();
        service.restart(&db, &paths, &remote).await.unwrap();
        assert!(!service.is_running(d.id));
        assert_eq!(db.get_download(d.id).await.unwrap().status, "paused");
        db.set_download_status(d.id, "downloading", None)
            .await
            .unwrap();
        db.close().await;
        let db = Database::open(&paths.database()).await.unwrap();
        service.restart(&db, &paths, &remote).await.unwrap();
        assert_eq!(finished(&db, d.id).await.status, "done");
        assert_eq!(std::fs::read(paths.root().join(d.path)).unwrap(), b"abcdef");
        assert_eq!(ranges.lock().unwrap().as_slice(), [Some("bytes=3-".into())]);
    }

    #[tokio::test]
    async fn stream_copy_resumes_and_plays_after_proxy_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let (url, ranges) = answers(vec![(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\n".into(),
            b"def".to_vec(), 1
        )]).await;
        let (db, paths, remote, _) = download_of(dir.path(), &url, None).await;
        let stream = kinora_db::SavedStream {
            location: "kinora-stream://v1/demo/series/42/1/2".into(),
            title: "Series · S01E02".into(),
            year: None,
            poster: None,
            kind: "torrent".into(),
            quality: "720p".into(),
            filename: "film.mp4".into(),
            source: None,
        };
        let d = db.add_stream_download(&stream).await.unwrap();
        let id = d.id;
        let subtitle = paths.subtitle_cache().join("episode.sv.srt");
        std::fs::create_dir_all(paths.subtitle_cache()).unwrap();
        std::fs::write(&subtitle, "1\n00:00:00,000 --> 00:00:01,000\nHej!").unwrap();
        db.remember_stream_subtitle(&stream.location, subtitle.to_str().unwrap())
            .await
            .unwrap();
        let file = paths.root().join(&d.path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(part_of(&file), b"abc").unwrap();
        let service = DownloadService::default();
        service
            .resume_stream(&db, &paths, d, Some(format!("{url}/torrent/film/0")))
            .await
            .unwrap();
        let done = finished(&db, id).await;
        assert_eq!(done.status, "done", "{:?}", done.error);
        assert_eq!((done.received_bytes, done.size_bytes), (6, Some(6)));
        assert_eq!(
            ranges.lock().unwrap().as_slice(),
            &[Some("bytes=3-".into())]
        );
        let (path, title) = service.playable(&db, &paths, &remote, id).await.unwrap();
        assert_eq!(title, stream.title);
        assert_eq!(std::fs::read(path).unwrap(), b"abcdef");
        let offline_key = done.stream_location.as_deref().unwrap();
        let tracks = db.downloaded_subtitles(offline_key).await.unwrap();
        assert_eq!(tracks.len(), 1);
        assert!(
            std::fs::read_to_string(&tracks[0])
                .unwrap()
                .ends_with("Hej!")
        );
        assert!(!part_of(&file).exists());
        // Offline and online playback address one logical episode, even
        // after closing the application and deleting its local media copy.
        let history = db
            .start_history(offline_key, Some(&stream.title))
            .await
            .unwrap();
        db.finish_history(history, 60_000, Some(60_000), true, None)
            .await
            .unwrap();
        db.close().await;
        let db = Database::open(&paths.database()).await.unwrap();
        service.remove(&db, &paths, id).await.unwrap();
        assert!(!file.exists());
        let progress = db
            .stream_progress("kinora-stream://v1/demo/series/42")
            .await
            .unwrap();
        assert_eq!(progress.len(), 1);
        assert!(progress[0].watched);
        assert_eq!(progress[0].location, offline_key);
        assert_eq!(db.saved_streams(None).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn downloads_finish_resume_play_and_go() {
        use kinora_network::MemoryStore;
        let dir = tempfile::tempdir().unwrap();
        let (addr, server_db, item, film) = server(dir.path()).await;
        let paths = AppPaths::at(dir.path().join("app"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        let remote = RemoteService::with_store(Arc::new(MemoryStore::default()));
        let server = remote
            .add(&db, "Studio", &addr, "Ada", "ada password")
            .await
            .unwrap();
        let service = DownloadService::default();

        // A whole download.
        let d = service
            .add(&db, &paths, &remote, server.id, item, None)
            .await
            .unwrap();
        assert_eq!(d.path, format!("downloads/{}/{item}-Heat.mp4", server.id));
        assert_eq!(d.subtitle.as_deref(), Some("1995"));
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "done", "{:?}", d.error);
        assert_eq!(
            (d.received_bytes, d.size_bytes),
            (film.len() as i64, Some(film.len() as i64))
        );
        assert!(d.completed_at.is_some());
        assert_eq!(std::fs::read(paths.root().join(&d.path)).unwrap(), film);
        assert_eq!(
            std::fs::read(paths.root().join(d.poster.as_ref().unwrap())).unwrap(),
            b"poster"
        );
        assert!(!service.is_running(d.id));
        assert!(
            service
                .add(&db, &paths, &remote, server.id, item, None)
                .await
                .is_err(),
            "one copy per item"
        );

        // Played offline: progress reaches the server, and the next play
        // starts from the server's position.
        let (location, title) = service.playable(&db, &paths, &remote, d.id).await.unwrap();
        assert_eq!(title, "Heat");
        remote
            .report(&db, &paths, &location, 42.0, Some(600.0), false)
            .await;
        let on_server = remote.item(&db, &paths, server.id, item).await.unwrap();
        assert_eq!(on_server["positionMs"], 42_000);
        db.clear_position(&location).await.unwrap();
        service.playable(&db, &paths, &remote, d.id).await.unwrap();
        assert_eq!(
            db.get_position(&location)
                .await
                .unwrap()
                .unwrap()
                .position_ms,
            42_000
        );

        // A paused download continues with a range: a marked prefix in the
        // .part file stays in place.
        service.remove(&db, &paths, d.id).await.unwrap();
        assert!(!paths.root().join(&d.path).exists());
        let again = db
            .add_download(&NewDownload {
                server_id: server.id,
                item_id: item,
                title: "Heat",
                subtitle: None,
                kind: "movie",
                poster: None,
                path: &d.path,
                max_height: None,
            })
            .await
            .unwrap();
        let file = paths.root().join(&again.path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(part_of(&file), vec![0xEE; 1_000_000]).unwrap();
        db.set_download_status(again.id, "paused", None)
            .await
            .unwrap();
        service
            .resume(&db, &paths, &remote, again.id)
            .await
            .unwrap();
        let again = finished(&db, again.id).await;
        assert_eq!(again.status, "done", "{:?}", again.error);
        let got = std::fs::read(&file).unwrap();
        assert_eq!(got.len(), film.len());
        assert!(
            got[..1_000_000].iter().all(|b| *b == 0xEE),
            "resumed, not restarted"
        );
        assert_eq!(&got[1_000_000..], &film[1_000_000..]);

        // Pausing a running download keeps what arrived.
        service.remove(&db, &paths, again.id).await.unwrap();
        let third = service
            .add(&db, &paths, &remote, server.id, item, None)
            .await
            .unwrap();
        let paused = service.pause(&db, &paths, third.id).await.unwrap();
        assert!(
            matches!(paused.status.as_str(), "paused" | "done"),
            "{}",
            paused.status
        );
        assert!(!service.is_running(third.id));

        // Unplayable until finished; a missing server is an error, not a hang.
        if paused.status == "paused" {
            assert!(
                service
                    .playable(&db, &paths, &remote, third.id)
                    .await
                    .is_err()
            );
        }

        // Removing the server's downloads deletes the folder.
        service.remove_server(&db, &paths, server.id).await.unwrap();
        assert!(db.list_downloads().await.unwrap().is_empty());
        assert!(!paths.downloads().join(server.id.to_string()).exists());
        let _ = server_db;
    }

    /// A server that stops before the size it announced leaves a copy
    /// marked failed, never done; the bytes that arrived are kept and the
    /// next try asks for the rest.
    #[tokio::test]
    async fn a_truncated_answer_fails_and_resumes_from_the_part() {
        let film: Vec<u8> = (0..5_000u32).map(|i| (i % 251) as u8).collect();
        let (url, ranges) = answers(vec![
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n".into(),
                film[..1_000].to_vec(),
                1,
            ),
            (
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
                     Content-Range: bytes 1000-{}/{}\r\nConnection: close\r\n\r\n",
                    film.len() - 1_000,
                    film.len() - 1,
                    film.len()
                ),
                film[1_000..].to_vec(),
                2,
            ),
        ])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, remote, d) = download_of(dir.path(), &url, None).await;
        let service = DownloadService::default();

        service.resume(&db, &paths, &remote, d.id).await.unwrap();
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "failed", "{:?}", d.error);
        assert!(d.error.is_some(), "the failure is recorded");
        let part = part_of(&paths.root().join(&d.path));
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 1_000);
        assert!(!paths.root().join(&d.path).exists());

        service.resume(&db, &paths, &remote, d.id).await.unwrap();
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "done", "{:?}", d.error);
        assert_eq!(std::fs::read(paths.root().join(&d.path)).unwrap(), film);
        assert_eq!(
            ranges.lock().unwrap().as_slice(),
            [None, Some("bytes=1000-".to_string())]
        );
    }

    /// A chunked answer that ends without its last chunk is a protocol
    /// error: failed, with the bytes that arrived kept.
    #[tokio::test]
    async fn a_stream_that_stops_without_its_last_chunk_fails() {
        let body = vec![9u8; 500];
        let raw = format!("{:x}\r\n", body.len()).into_bytes();
        let mut chunked = raw;
        chunked.extend_from_slice(&body);
        chunked.extend_from_slice(b"\r\n");
        // No `0\r\n\r\n` terminator: the connection closes mid-body.
        let (url, _) = answers(vec![(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".into(),
            chunked,
            1,
        )])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, remote, d) = download_of(dir.path(), &url, None).await;
        let service = DownloadService::default();

        service.resume(&db, &paths, &remote, d.id).await.unwrap();
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "failed", "{:?}", d.error);
        let part = part_of(&paths.root().join(&d.path));
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 500);
        assert!(!paths.root().join(&d.path).exists());
    }

    /// A server that sends more than the range it announced is refused;
    /// the announced range's bytes are kept.
    #[tokio::test]
    async fn a_body_larger_than_its_range_fails_and_keeps_the_part() {
        for pieces in [1, 2, 3] {
            check_excess_body(pieces).await;
        }
    }

    async fn check_excess_body(pieces: usize) {
        let seed = vec![0xEEu8; 1_000];
        let (url, _) = answers(vec![(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 1500\r\n\
             Content-Range: bytes 1000-1999/2000\r\nConnection: close\r\n\r\n"
                .into(),
            vec![7u8; 1_500],
            pieces,
        )])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, remote, d) = download_of(dir.path(), &url, Some(&seed)).await;
        let service = DownloadService::default();

        service.resume(&db, &paths, &remote, d.id).await.unwrap();
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "failed", "{:?}", d.error);
        assert!(d.error.as_deref().unwrap_or("").contains("more bytes"));
        assert_eq!(d.received_bytes, 2_000);
        let part = part_of(&paths.root().join(&d.path));
        let got = std::fs::read(&part).unwrap();
        assert_eq!(
            got.len(),
            2_000,
            "the announced range is kept, the rest not"
        );
        assert!(got[..1_000].iter().all(|b| *b == 0xEE));
        assert_eq!(&got[1_000..], &[7u8; 1_000]);
        assert!(!paths.root().join(&d.path).exists());
    }

    /// A body shorter than the range it answers is refused; the bytes
    /// that did arrive are kept.
    #[tokio::test]
    async fn a_body_shorter_than_its_range_fails_and_keeps_the_part() {
        let seed = vec![0xEEu8; 1_000];
        let (url, _) = answers(vec![(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 500\r\n\
             Content-Range: bytes 1000-1999/2000\r\nConnection: close\r\n\r\n"
                .into(),
            vec![7u8; 500],
            1,
        )])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, remote, d) = download_of(dir.path(), &url, Some(&seed)).await;
        let service = DownloadService::default();

        service.resume(&db, &paths, &remote, d.id).await.unwrap();
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "failed", "{:?}", d.error);
        let part = part_of(&paths.root().join(&d.path));
        let got = std::fs::read(&part).unwrap();
        assert_eq!(got.len(), 1_500);
        assert!(got[..1_000].iter().all(|b| *b == 0xEE));
        assert!(!paths.root().join(&d.path).exists());
    }

    /// A range that starts somewhere else than the byte asked for is
    /// refused before the `.part` file is touched.
    #[tokio::test]
    async fn a_range_that_starts_elsewhere_fails_and_keeps_the_part() {
        let seed = vec![0xEEu8; 1_000];
        let (url, _) = answers(vec![(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 1000\r\n\
             Content-Range: bytes 0-999/2000\r\nConnection: close\r\n\r\n"
                .into(),
            vec![7u8; 1_000],
            1,
        )])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (db, paths, remote, d) = download_of(dir.path(), &url, Some(&seed)).await;
        let service = DownloadService::default();

        service.resume(&db, &paths, &remote, d.id).await.unwrap();
        let d = finished(&db, d.id).await;
        assert_eq!(d.status, "failed", "{:?}", d.error);
        assert!(
            d.error
                .as_deref()
                .unwrap_or("")
                .contains("instead of byte 1000"),
            "{:?}",
            d.error
        );
        let part = part_of(&paths.root().join(&d.path));
        assert_eq!(std::fs::read(&part).unwrap(), seed);
        assert!(!paths.root().join(&d.path).exists());
    }

    #[test]
    fn playlists_are_read_safely() {
        let text = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:EVENT\n#EXTINF:4.000000,\nseg00000.ts\n#EXTINF:3.5,\nseg00001.ts\n#EXTINF:4,\n../library.db\n";
        let (segments, complete) = parse_playlist(text);
        assert_eq!(
            segments,
            vec![
                ("seg00000.ts".to_string(), 4.0),
                ("seg00001.ts".to_string(), 3.5)
            ]
        );
        assert!(!complete);
        let (_, complete) = parse_playlist(&format!("{text}#EXT-X-ENDLIST\n"));
        assert!(complete);
        assert_eq!(segment_name("https://elsewhere/x.ts"), None);
    }

    /// A smaller copy: the server encodes a 720p clip down to 240p and the
    /// app remuxes the HLS stream into an MP4 file.
    #[tokio::test]
    async fn smaller_copies_are_transcoded_by_the_server() {
        use kinora_core::LibraryKind;
        use kinora_db::{FileRecord, ItemPlacement, StreamRecord};
        use kinora_network::MemoryStore;
        use kinora_server::{AppState, auth};
        let have = |t: &str| {
            std::process::Command::new(t)
                .arg("-version")
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if !have("ffmpeg") || !have("ffprobe") {
            eprintln!("skipped: ffmpeg and ffprobe are needed");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let spaths = AppPaths::at(dir.path().join("server"));
        spaths.ensure().unwrap();
        let sdb = Database::open(&spaths.database()).await.unwrap();
        let clip = dir.path().join("Clip.mkv");
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=1280x720:rate=24:duration=9",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=9"])
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "48",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&clip)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let lib = sdb
            .create_library("Films", LibraryKind::Movies)
            .await
            .unwrap()
            .id;
        let file = sdb
            .upsert_file(&FileRecord {
                library_id: lib,
                path: clip.to_str().unwrap().into(),
                size_bytes: std::fs::metadata(&clip).unwrap().len() as i64,
                modified_at: 1,
                kind: "video".into(),
                duration_ms: Some(9_000),
                height: Some(720),
                streams: vec![
                    StreamRecord {
                        stream_index: 0,
                        kind: "video".into(),
                        codec: Some("h264".into()),
                        height: Some(720),
                        ..Default::default()
                    },
                    StreamRecord {
                        stream_index: 1,
                        kind: "audio".into(),
                        codec: Some("aac".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            })
            .await
            .unwrap();
        let item = sdb
            .place_file(
                lib,
                file,
                &ItemPlacement::Movie {
                    title: "Clip".into(),
                    year: None,
                },
            )
            .await
            .unwrap();
        sdb.create_user("Ada", &auth::hash_password("ada password").unwrap(), false)
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let state = Arc::new(AppState::new(sdb.clone(), spaths, 2));
        tokio::spawn(kinora_server::serve(
            state.clone(),
            listener,
            std::future::pending(),
        ));

        let paths = AppPaths::at(dir.path().join("app"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        let remote = RemoteService::with_store(Arc::new(MemoryStore::default()));
        let server = remote
            .add(&db, "Studio", &addr, "Ada", "ada password")
            .await
            .unwrap();
        let service = DownloadService::default();
        assert!(
            service
                .add(&db, &paths, &remote, server.id, item, Some(100))
                .await
                .is_err()
        );
        let d = service
            .add(&db, &paths, &remote, server.id, item, Some(240))
            .await
            .unwrap();
        assert_eq!(
            d.path,
            format!("downloads/{}/{item}-Clip-240p.mp4", server.id)
        );
        assert_eq!(d.max_height, Some(240));
        let mut d = d;
        for _ in 0..1200 {
            d = db.get_download(d.id).await.unwrap();
            if d.status != "downloading" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(d.status, "done", "{:?}", d.error);
        assert_eq!(d.progress, Some(1.0));
        let file = paths.root().join(&d.path);
        assert_eq!(
            d.size_bytes,
            Some(std::fs::metadata(&file).unwrap().len() as i64)
        );
        let out = tokio::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,height:format=format_name,duration",
                "-of",
                "json",
            ])
            .arg(&file)
            .output()
            .await
            .unwrap();
        let probe: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(
            probe["format"]["format_name"]
                .as_str()
                .unwrap_or("")
                .contains("mp4"),
            "{probe}"
        );
        let duration: f64 = probe["format"]["duration"]
            .as_str()
            .unwrap_or("0")
            .parse()
            .unwrap();
        assert!((duration - 9.0).abs() < 1.0, "the whole clip: {duration}");
        let streams = probe["streams"].as_array().unwrap();
        assert!(
            streams
                .iter()
                .any(|s| s["codec_type"] == "video" && s["height"] == 240),
            "{probe}"
        );
        assert!(
            streams.iter().any(|s| s["codec_type"] == "audio"),
            "{probe}"
        );
        assert!(
            state.transcoder.sessions().is_empty(),
            "the server session was ended"
        );

        // Streaming at a set quality: the server transcodes from the resume
        // point, and the player gets the playlist through the local proxy.
        let location = format!("{}/api/items/{item}/stream", server.url);
        remote
            .set_stream_quality(&db, server.id, Some(240))
            .await
            .unwrap();
        let source = remote
            .player_source(&db, &location, 3.0)
            .await
            .unwrap()
            .unwrap();
        assert!(source.transcoded);
        assert_eq!(source.duration, Some(9.0));
        assert!(
            source.url.starts_with("http://127.0.0.1:") && source.url.ends_with("/index.m3u8"),
            "{}",
            source.url
        );
        let playlist = {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let rest = source.url.strip_prefix("http://").unwrap();
            let (host, path) = rest.split_once('/').unwrap();
            let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
            s.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        };
        assert!(
            playlist.starts_with("HTTP/1.1 200") && playlist.contains("seg00000.ts"),
            "{playlist}"
        );
        let first = state.transcoder.sessions();
        assert_eq!(first.len(), 1);
        // The next item (here the same one again) ends the previous stream.
        let again = remote
            .player_source(&db, &location, 0.0)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(again.url, source.url);
        let second = state.transcoder.sessions();
        assert_eq!(second.len(), 1);
        assert_ne!(first, second);
        // Back to the original file: no transcoding, the stream ended.
        remote
            .set_stream_quality(&db, server.id, None)
            .await
            .unwrap();
        let direct = remote
            .player_source(&db, &location, 3.0)
            .await
            .unwrap()
            .unwrap();
        assert!(!direct.transcoded && direct.url.ends_with(&format!("/items/{item}")));
        assert!(state.transcoder.sessions().is_empty());
    }

    #[test]
    fn names_and_extensions() {
        assert_eq!(
            safe_name("Heat: Director's Cut / 1995"),
            "Heat_ Director_s Cut _ 1995"
        );
        assert_eq!(safe_name("..."), "item");
        let detail = serde_json::json!({ "files": [{ "path": "Heat (1995).MP4" }] });
        assert_eq!(extension_of(&detail), "mp4");
        assert_eq!(extension_of(&serde_json::json!({})), "mkv");
        let odd = serde_json::json!({ "files": [{ "path": "a.b/c" }] });
        assert_eq!(extension_of(&odd), "mkv");
        let ep = serde_json::json!({ "kind": "episode", "parentTitle": "Northbound", "seasonNumber": 1, "episodeNumber": 2 });
        assert_eq!(subtitle_of(&ep).as_deref(), Some("Northbound · S01E02"));
        assert_eq!(
            subtitle_of(&serde_json::json!({ "kind": "movie", "year": 1995 })).as_deref(),
            Some("1995")
        );
    }
}
