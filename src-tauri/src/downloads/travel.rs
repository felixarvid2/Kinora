//! Automatic downloads are marked at insertion. A manual copy can never
//! become eligible for travel cleanup through a title or a filename match.
use super::*;
use kinora_playback::{
    LoadOptions, PlaybackSnapshot, Player, PlayerConfig, PlayerEvent, SubtitleChoice,
};
use tauri::State;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub gib: u16,
    pub charging: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            gib: 10,
            charging: false,
        }
    }
}
impl Policy {
    pub(super) fn load(paths: &AppPaths) -> Self {
        std::fs::read(paths.root().join("travel-policy.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub(super) fn waiting(self) -> bool {
        #[cfg(target_os = "android")]
        if self.charging {
            return !crate::android::charging();
        }
        false
    }
    pub(super) fn remaining(self, copies: &[Download], current: i64) -> u64 {
        let used = copies
            .iter()
            .filter(|d| d.travel && d.id != current)
            .map(|d| d.received_bytes.max(0) as u64)
            .fold(0u64, u64::saturating_add);
        (u64::from(self.gib) << 30).saturating_sub(used)
    }
}

#[tauri::command]
pub fn travel_policy(
    state: State<'_, crate::AppState>,
    downloads: State<'_, DownloadService>,
    policy: Option<Policy>,
) -> CommandResult<Policy> {
    let mut current = downloads.policy.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(value) = policy {
        if !(1..=512).contains(&value.gib) {
            return Err(CommandError::Invalid("invalid storage limit".into()));
        }
        let path = state.paths.root().join("travel-policy.json");
        std::fs::write(&path, serde_json::json!(value).to_string())
            .map_err(|e| CommandError::Internal(e.to_string()))?;
        *current = value;
    }
    Ok(*current)
}

#[derive(serde::Deserialize)]
pub struct Choice {
    language: String,
    #[serde(default)]
    forced: bool,
    #[serde(default)]
    sdh: bool,
}

// No queue events or history writes. Require a decoded frame after selecting
// the local audio and text streams. No fallback to a network replay.
fn inspect(
    path: &Path,
    external: Vec<String>,
    audio: Option<String>,
    text: Option<Choice>,
) -> Option<PlaybackSnapshot> {
    let mut config = PlayerConfig::headless(path.parent()?.to_owned());
    config.audio_languages = audio.into_iter().collect();
    config.subtitle_auto_select = text.is_some();
    let (tx, rx) = std::sync::mpsc::channel();
    let player = Player::new(config, move |event| {
        let _ = tx.send(event);
    })
    .ok()?;
    let choice = text.map(|c| SubtitleChoice::from_profile(&c.language, c.forced, c.sdh));
    let options = LoadOptions {
        paused: true,
        subtitle_track: choice.is_none().then_some(None),
        subtitle_choice: choice,
        external_subtitles: external,
        ..Default::default()
    };
    player.load(path.to_str()?, options).ok()?;
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        match rx
            .recv_timeout(until.checked_duration_since(Instant::now())?)
            .ok()?
        {
            PlayerEvent::FirstFrame { .. } => break,
            PlayerEvent::Ended { .. } | PlayerEvent::Shutdown => return None,
            _ => {}
        }
    }
    // Property change events for the tracks can follow the video event.
    std::thread::sleep(Duration::from_millis(150));
    let mut snapshot = player.snapshot();
    snapshot.location = None;
    snapshot.media_title = None;
    (snapshot.has_video && !snapshot.idle && snapshot.paused).then_some(snapshot)
}

#[tauri::command]
pub async fn travel_check(
    state: State<'_, crate::AppState>,
    id: i64,
    audio: Option<String>,
    text: Option<Choice>,
) -> CommandResult<Option<PlaybackSnapshot>> {
    static DECODER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _permit = DECODER
        .acquire()
        .await
        .map_err(|_| CommandError::Invalid("busy".into()))?;
    let d = state.db.get_download(id).await?;
    if d.status != "done" {
        return Ok(None);
    }
    let file = state.paths.root().join(&d.path);
    let Ok(path) = file.canonicalize() else {
        return Ok(None);
    };
    if !state
        .paths
        .root()
        .join("downloads")
        .canonicalize()
        .is_ok_and(|root| path.starts_with(root))
        || !path.metadata().is_ok_and(|f| {
            f.is_file() && f.len() > 0 && d.size_bytes.is_none_or(|n| n as u64 == f.len())
        })
    {
        return Ok(None);
    }
    let external = if let Some(location) = d.stream_location {
        state
            .db
            .downloaded_subtitles(&location)
            .await?
            .into_iter()
            .filter(|p| Path::new(p).is_absolute() && Path::new(p).is_file())
            .collect()
    } else {
        vec![]
    };
    tokio::task::spawn_blocking(move || inspect(&path, external, audio, text))
        .await
        .map_err(|e| CommandError::Internal(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn preflight_decodes_three_offline_episodes_with_swedish_text_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("episode.mkv");
        let srt = dir.path().join("episode.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:02,000\nHej!\n").unwrap();
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=192x108:d=3",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=d=3",
                    "-i"
                ])
                .arg(&srt)
                .args([
                    "-map",
                    "0",
                    "-map",
                    "1",
                    "-map",
                    "2",
                    "-c:s",
                    "srt",
                    "-metadata:s:s:0",
                    "language=swe",
                    "-metadata:s:a:0",
                    "language=eng"
                ])
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
        let paths = AppPaths::at(dir.path().join("app"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        for i in 1..=3 {
            let stream = kinora_db::SavedStream {
                location: format!(
                    "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/{i}"
                ),
                title: format!("Series · S01E0{i}"),
                year: None,
                poster: None,
                kind: "direct".into(),
                quality: "720p".into(),
                filename: format!("Series.S01E0{i}.mkv"),
                source: Some(format!("https://example.invalid/{i}.mkv")),
            };
            let d = db.queue_stream_copy(&stream, true).await.unwrap();
            let copy = paths.root().join(d.path);
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            let size = std::fs::copy(&file, &copy).unwrap() as i64;
            db.set_download_progress(d.id, size, Some(size))
                .await
                .unwrap();
            db.set_download_status(d.id, "done", None).await.unwrap();
        }
        db.close().await;
        let db = Database::open(&paths.database()).await.unwrap();
        let service = DownloadService::for_profile(&paths);
        let remote = RemoteService::default();
        service.restart(&db, &paths, &remote).await.unwrap();
        let mut copies = db.list_downloads().await.unwrap();
        assert_eq!(copies.len(), 3);
        for d in &copies {
            assert!(d.travel);
            let (path, _) = service.playable(&db, &paths, &remote, d.id).await.unwrap();
            let s = inspect(
                Path::new(&path),
                vec![],
                Some("en".into()),
                Some(Choice {
                    language: "sv".into(),
                    forced: false,
                    sdh: false,
                }),
            )
            .unwrap();
            assert!(s.subtitle_track.is_some() && s.audio_track.is_some());
        }
        // An existing manual file consumes no travel budget. The file
        // being resumed must not count twice, even if partially written.
        let policy = Policy {
            gib: 1,
            charging: false,
        };
        copies[0].travel = false;
        copies[0].received_bytes = i64::MAX;
        copies[1].received_bytes = 1024;
        assert_eq!(policy.remaining(&copies, copies[2].id), (1 << 30) - 1024);
        copies[1].received_bytes = 1 << 31;
        assert_eq!(policy.remaining(&copies, copies[2].id), 0);
        std::fs::write(&file, b"broken").unwrap();
        assert!(inspect(&file, vec![], None, None).is_none());
    }
}
