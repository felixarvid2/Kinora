//! Offline copies of items on Kinora servers. A download fetches the
//! server's direct-play stream into `downloads/<server>/` below the data
//! folder, writing to a `.part` file that a paused or interrupted download
//! continues with an HTTP range. A finished copy plays like any local file;
//! its progress is still sent to the server when it can be reached.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kinora_core::AppPaths;
use kinora_db::{Database, Download, NewDownload, PositionUpdate};
use kinora_network::ServerClient;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::task::AbortHandle;

use crate::remote::RemoteService;
use crate::{CommandError, CommandResult};

/// How often progress is written to the database while downloading.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct DownloadService {
    running: Arc<Mutex<HashMap<i64, AbortHandle>>>,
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

impl DownloadService {
    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<i64, AbortHandle>> {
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
    ) -> CommandResult<Download> {
        let detail = remote.item(db, paths, server_id, item_id).await?;
        let kind = detail["kind"].as_str().unwrap_or("video").to_string();
        if !matches!(kind.as_str(), "movie" | "episode" | "track" | "video") {
            return Err(CommandError::Invalid(
                "only films, episodes, tracks and videos can be downloaded".into(),
            ));
        }
        let title = detail["title"].as_str().unwrap_or("Untitled").to_string();
        let path = format!(
            "downloads/{server_id}/{item_id}-{}.{}",
            safe_name(&title),
            extension_of(&detail)
        );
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
        };
        let running = self.running.clone();
        // Hold the lock while spawning, so the task cannot finish and
        // remove itself before it is recorded.
        {
            let mut guard = self.running();
            let handle = tokio::spawn(async move {
                let result = job.run().await;
                match &result {
                    Ok(()) => {
                        let _ = job.db.set_download_status(id, "done", None).await;
                    }
                    Err(e) => {
                        tracing::warn!(download = id, error = %e, "download failed");
                        let _ = job.db.set_download_status(id, "failed", Some(e)).await;
                    }
                }
                running
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            });
            guard.insert(id, handle.abort_handle());
        }
        Ok(db.get_download(id).await?)
    }

    /// Stop a running download; it continues from where it stopped.
    pub async fn pause(&self, db: &Database, paths: &AppPaths, id: i64) -> CommandResult<Download> {
        if let Some(handle) = self.running().remove(&id) {
            handle.abort();
        }
        let d = db.get_download(id).await?;
        if d.status != "done" {
            let have = std::fs::metadata(part_of(&paths.root().join(&d.path)))
                .map(|m| m.len() as i64)
                .unwrap_or(0);
            db.set_download_progress(id, have, None).await?;
            db.set_download_status(id, "paused", None).await?;
        }
        Ok(db.get_download(id).await?)
    }

    /// Stop it if running and delete the copy.
    pub async fn remove(&self, db: &Database, paths: &AppPaths, id: i64) -> CommandResult<()> {
        if let Some(handle) = self.running().remove(&id) {
            handle.abort();
        }
        let d = db.remove_download(id).await?;
        let file = paths.root().join(&d.path);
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
        let file = paths.root().join(&d.path).canonicalize().map_err(|_| {
            CommandError::NotFound(format!("the downloaded copy of {} is missing", d.title))
        })?;
        let location = file.display().to_string();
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
}

impl Job {
    async fn run(&self) -> Result<(), String> {
        let part = part_of(&self.file);
        if let Some(dir) = self.file.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|e| e.to_string())?;
        }
        let have = tokio::fs::metadata(&part)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        let mut t = self
            .client
            .transfer(
                &self.base,
                &self.token,
                &format!("/api/items/{}/stream", self.item),
                have,
            )
            .await
            .map_err(|e| e.to_string())?;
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
        let _ = self
            .db
            .set_download_progress(self.id, received as i64, total)
            .await;
        let mut last = Instant::now();
        while let Some(chunk) = t
            .response
            .chunk()
            .await
            .map_err(|e| e.without_url().to_string())?
        {
            out.write_all(&chunk).await.map_err(|e| e.to_string())?;
            received += chunk.len() as u64;
            if last.elapsed() >= PROGRESS_EVERY {
                last = Instant::now();
                let _ = self
                    .db
                    .set_download_progress(self.id, received as i64, None)
                    .await;
            }
        }
        out.flush().await.map_err(|e| e.to_string())?;
        out.sync_all().await.map_err(|e| e.to_string())?;
        drop(out);
        let _ = self
            .db
            .set_download_progress(self.id, received as i64, None)
            .await;
        if let Some(total) = t.total
            && received != total
        {
            return Err(format!(
                "the server sent {received} of {total} bytes; resume to fetch the rest"
            ));
        }
        tokio::fs::rename(&part, &self.file)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
            .add(&db, &paths, &remote, server.id, item)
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
                .add(&db, &paths, &remote, server.id, item)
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
            .add(&db, &paths, &remote, server.id, item)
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
