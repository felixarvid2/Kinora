use kinora_core::MediaKind;
use kinora_core::settings::HwDecode;
use kinora_db::{HistoryEntry, PlaybackPosition};
use kinora_playback::{PlaybackSnapshot, VideoAdjustments};
use serde::Deserialize;
use tauri::{AppHandle, Manager, State};

use crate::playback::{OpenResult, PlaybackService};
use crate::{AppState, CommandResult};

#[tauri::command]
pub async fn cast_devices() -> CommandResult<Vec<kinora_cast::Device>> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(target_os = "android")]
        let _multicast = crate::android::Multicast::acquire();
        kinora_cast::discover().map_err(|e| crate::CommandError::Playback(e.to_string()))
    })
    .await
    .map_err(|e| crate::CommandError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn cast_stream_kind(
    playback: State<'_, PlaybackService>,
    torrents: State<'_, kinora_torrent::TorrentService>,
    remote: State<'_, crate::remote::RemoteService>,
    state: State<'_, AppState>,
    location: String,
) -> CommandResult<Option<&'static str>> {
    if remote.server_of(&state.db, &location).await.is_some() {
        return Ok(Some("library"));
    }
    Ok(playback.cast_stream_kind(&location, &torrents).await)
}

#[tauri::command]
pub async fn cast_quality(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    location: String,
    quality: kinora_cast::Quality,
) -> CommandResult<()> {
    // Preserve the running session if this device cannot encode the request.
    playback
        .cast_preview(&app, &location, quality, None, Default::default())
        .await?;
    playback.cast_quality(&location, quality)
}

#[tauri::command]
pub async fn cast_preview(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    location: String,
    quality: kinora_cast::Quality,
    destination: Option<String>,
) -> CommandResult<&'static str> {
    let receiver = kinora_cast::Receiver {
        app_id: app
            .state::<AppState>()
            .settings
            .read()
            .await
            .playback
            .cast_receiver_id
            .clone(),
        ..Default::default()
    };
    playback
        .cast_preview(&app, &location, quality, destination.as_deref(), receiver)
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cast_start(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    address: std::net::Ipv4Addr,
    name: String,
    location: String,
    quality: Option<kinora_cast::Quality>,
    autoplay: Option<bool>,
    stream_server: Option<crate::remote::StreamServer>,
    presentation: Option<kinora_cast::Receiver>,
) -> CommandResult<()> {
    use tauri::Manager;
    if playback.screen_pending() {
        return Err(crate::CommandError::Invalid(
            "screen transfer pending".into(),
        ));
    }
    let mut receiver = presentation.unwrap_or_default();
    {
        let state = app.state::<AppState>();
        let settings = state.settings.read().await;
        receiver.app_id = settings.playback.cast_receiver_id.clone();
        receiver.swedish = settings.interface.language == kinora_core::settings::UiLanguage::Sv;
    }
    playback
        .cast(
            app,
            address,
            name,
            location,
            (
                quality.unwrap_or_default(),
                autoplay.unwrap_or_default(),
                stream_server,
                receiver,
            ),
        )
        .await
}

/// Open a file path or URL. Resumes from the stored position unless
/// `resume` is false.
#[tauri::command]
pub async fn player_open(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    location: String,
    resume: Option<bool>,
) -> CommandResult<OpenResult> {
    playback.open(&app, location, resume.unwrap_or(true)).await
}

#[tauri::command]
pub fn player_state(playback: State<'_, PlaybackService>) -> Option<PlaybackSnapshot> {
    playback.snapshot()
}

/// Every player control, as one tagged command so the IPC surface stays small.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PlayerCommand {
    Play,
    Pause,
    TogglePause,
    Stop,
    ResolveResume { id: u32, seconds: Option<f64> },
    SeekTo { seconds: f64 },
    SeekBy { seconds: f64 },
    FrameStep,
    FrameBackStep,
    SetVolume { volume: f64 },
    SetMuted { muted: bool },
    SetSpeed { speed: f64 },
    SetAudioTrack { id: Option<i64> },
    SetSubtitleTrack { id: Option<i64> },
    SetSecondarySubtitleTrack { id: Option<i64> },
    AddSubtitle { path: String },
    SetSubtitleDelay { seconds: f64 },
    SetAudioDelay { seconds: f64 },
    SetChapter { index: i64 },
    StepChapter { delta: i64 },
    CycleAbLoop,
    ClearAbLoop,
    SetAspect { aspect: String },
    SetAudioDevice { name: String },
    SetFullscreen { fullscreen: bool },
    SetOnTop { on_top: bool },
    SetHwdec { hwdec: HwDecode },
    SetVideoAdjustments { adjustments: VideoAdjustments },
}

#[tauri::command]
pub async fn player_command(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    command: PlayerCommand,
) -> CommandResult<()> {
    use PlayerCommand as C;
    if playback.screen_pending()
        && (playback.screen_held()
            || !matches!(
                command,
                C::Pause
                    | C::SeekTo { .. }
                    | C::SetAudioTrack { .. }
                    | C::SetSubtitleTrack { .. }
                    | C::SetSecondarySubtitleTrack { .. }
                    | C::SetAudioDelay { .. }
                    | C::SetSubtitleDelay { .. }
            ))
    {
        return Err(crate::CommandError::Invalid(
            "screen transfer pending".into(),
        ));
    }
    if let Some(s) = playback.snapshot().filter(|s| s.cast_device.is_some()) {
        use kinora_cast::Control;
        return playback.cast_control(match command {
            C::Play => Control::Pause(false),
            C::Pause => Control::Pause(true),
            C::TogglePause => Control::Pause(!s.paused),
            C::Stop => Control::Stop,
            C::SeekTo { seconds } => Control::Seek(seconds),
            C::SeekBy { seconds } => Control::Seek(s.position + seconds),
            C::SetVolume { volume } => Control::Volume(volume),
            C::SetMuted { muted } => Control::Mute(muted),
            C::SetSubtitleTrack { id } => return playback.cast_subtitle(id),
            C::SetAudioTrack { id: Some(id) } => return playback.cast_audio(id),
            _ => {
                return Err(crate::CommandError::Playback(
                    "Stop casting before changing this setting".into(),
                ));
            }
        });
    }
    // Seeks may need a new stream from a server, which is async.
    match &command {
        C::AddSubtitle { path } => {
            let location = playback.session_location();
            playback.with_player(|p| p.add_subtitle(path))?;
            if let Some(key) = location.filter(|key| key.starts_with("kinora-stream://v1/"))
                && std::path::Path::new(path).is_absolute()
                && tokio::fs::metadata(path).await.is_ok_and(|f| f.is_file())
            {
                app.state::<AppState>()
                    .db
                    .remember_stream_subtitle(&key, path)
                    .await?;
            }
            return Ok(());
        }
        C::SeekTo { seconds } => return playback.seek(&app, *seconds).await,
        C::SeekBy { seconds } => {
            let position = playback.snapshot().map(|s| s.position).unwrap_or(0.0);
            return playback.seek(&app, position + *seconds).await;
        }
        _ => {}
    }
    playback.with_player(|p| match &command {
        C::ResolveResume { id, seconds } => p.resolve_resume(*id, *seconds),
        C::Play => p.play(),
        C::Pause => p.pause(),
        C::TogglePause => p.toggle_pause(),
        C::Stop => p.stop(),
        C::SeekTo { .. } | C::SeekBy { .. } => unreachable!("handled above"),
        C::FrameStep => p.frame_step(),
        C::FrameBackStep => p.frame_back_step(),
        C::SetVolume { volume } => p.set_volume(*volume),
        C::SetMuted { muted } => p.set_muted(*muted),
        C::SetSpeed { speed } => p.set_speed(*speed),
        C::SetAudioTrack { id } => p.set_audio_track(*id),
        C::SetSubtitleTrack { id } => p.set_subtitle_track(*id),
        C::SetSecondarySubtitleTrack { id } => p.set_secondary_subtitle_track(*id),
        C::AddSubtitle { .. } => unreachable!("handled above"),
        C::SetSubtitleDelay { seconds } => p.set_subtitle_delay(*seconds),
        C::SetAudioDelay { seconds } => p.set_audio_delay(*seconds),
        C::SetChapter { index } => p.set_chapter(*index),
        C::StepChapter { delta } => p.step_chapter(*delta),
        C::CycleAbLoop => p.cycle_ab_loop(),
        C::ClearAbLoop => p.clear_ab_loop(),
        C::SetAspect { aspect } => p.set_aspect(aspect),
        C::SetAudioDevice { name } => p.set_audio_device(name),
        C::SetFullscreen { fullscreen } => p.set_fullscreen(*fullscreen),
        C::SetOnTop { on_top } => p.set_on_top(*on_top),
        C::SetHwdec { hwdec } => p.set_hwdec(*hwdec),
        C::SetVideoAdjustments { adjustments } => p.set_video_adjustments(adjustments),
    })
}

/// Save a screenshot; returns the file path.
#[tauri::command]
pub fn player_screenshot(
    playback: State<'_, PlaybackService>,
    with_subtitles: bool,
) -> CommandResult<String> {
    playback
        .with_player(|p| p.screenshot(with_subtitles))
        .map(|p| {
            #[cfg(target_os = "android")]
            let p = crate::android::save_picture(p);
            p.display().to_string()
        })
}

#[tauri::command]
pub async fn playback_history(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> CommandResult<Vec<HistoryEntry>> {
    Ok(state
        .db
        .recent_history(limit.unwrap_or(50).clamp(1, 500))
        .await?)
}

#[tauri::command]
pub async fn continue_watching(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> CommandResult<Vec<PlaybackPosition>> {
    Ok(state
        .db
        .in_progress(limit.unwrap_or(20).clamp(1, 200))
        .await?)
}

#[tauri::command]
pub async fn stream_replay(
    state: State<'_, AppState>,
    location: String,
) -> CommandResult<Option<kinora_db::StreamReplay>> {
    Ok(state.db.stream_replay(&location).await?)
}

#[tauri::command]
pub async fn playback_position(
    state: State<'_, AppState>,
    location: String,
) -> CommandResult<Option<PlaybackPosition>> {
    Ok(state.db.get_position(&location).await?)
}

/// Only read files belonging to saved resume points. Never open a network
/// stream or start a torrent just because the user visited Home.
#[tauri::command]
pub async fn resume_thumbnail(
    state: State<'_, AppState>,
    torrents: State<'_, kinora_torrent::TorrentService>,
    location: String,
    cached_filename: Option<String>,
) -> CommandResult<Option<String>> {
    if !state.settings.read().await.library.generate_thumbnails {
        return Ok(None);
    }
    let Some(point) = state.db.get_position(&location).await? else {
        return Ok(None);
    };
    if point.file_id.is_some() || point.position_ms <= 0 {
        return Ok(None);
    }
    let video = if std::path::Path::new(&location).is_absolute() {
        std::path::PathBuf::from(location)
    } else if location.starts_with("kinora-stream://") {
        let Some(name) = cached_filename else {
            return Ok(None);
        };
        let Some(video) = torrents.cached_video_named(name.into()).await else {
            return Ok(None);
        };
        video
    } else if let Some(video) = torrents.cached_video(&location).await {
        video
    } else {
        return Ok(None);
    };
    Ok(kinora_media::thumbnail::resume_frame(&state.paths, &video, point.position_ms).await)
}

/// Only already indexed local media from the active profile. Avoid competing
/// with playback, revealing unwatched episode frames, or receiving file paths
/// from cards (particularly remote catalogue cards).
#[tauri::command]
pub async fn preview_frames(
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    item_id: i64,
) -> CommandResult<tauri::ipc::Response> {
    let allow_episodes = {
        let s = state.settings.read().await;
        if !s.interface.tv_previews
            || s.interface.reduce_motion
            || !s.library.generate_thumbnails
            || playback.session_location().is_some()
        {
            return Ok(tauri::ipc::Response::new(Vec::new()));
        }
        !s.interface.hide_spoilers
    };
    let item = state.db.item_summary(item_id).await?;
    if (item.kind == "movie" || (item.kind == "episode" && (item.watched || allow_episodes)))
        && let Some(duration) = item.runtime_ms.filter(|ms| *ms >= 4000)
    {
        let (_, path) = state.db.playable_file(item_id).await?;
        let from = (duration as f64 / 10000.0).min(60.0);
        let bytes =
            kinora_media::thumbnail::preview_frames(std::path::Path::new(&path), from).await;
        return Ok(tauri::ipc::Response::new(bytes.unwrap_or_default()));
    }
    Ok(tauri::ipc::Response::new(Vec::new()))
}

#[tauri::command]
pub async fn playback_sample(
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    location: String,
    request: crate::playback::sample::Request,
) -> CommandResult<tauri::ipc::Response> {
    if matches!(
        request,
        crate::playback::sample::Request::Scene { .. }
            | crate::playback::sample::Request::Seek { .. }
    ) && !state.settings.read().await.library.generate_thumbnails
    {
        return Ok(tauri::ipc::Response::new(Vec::new()));
    }
    Ok(tauri::ipc::Response::new(
        playback
            .sample(&location, request)
            .await
            .unwrap_or_default(),
    ))
}

/// Extensions for the "Open file" dialog filter.
#[tauri::command]
pub fn playable_extensions() -> Vec<&'static str> {
    MediaKind::playable_extensions().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_deserialise_from_frontend_json() {
        let c: PlayerCommand =
            serde_json::from_str(r#"{"type":"resolve_resume","id":13,"seconds":null}"#).unwrap();
        assert!(matches!(
            c,
            PlayerCommand::ResolveResume {
                id: 13,
                seconds: None
            }
        ));
        let c: PlayerCommand = serde_json::from_str(r#"{"type":"seek_by","seconds":-10}"#).unwrap();
        assert!(matches!(c, PlayerCommand::SeekBy { seconds } if seconds == -10.0));
        let c: PlayerCommand =
            serde_json::from_str(r#"{"type":"set_subtitle_track","id":null}"#).unwrap();
        assert!(matches!(c, PlayerCommand::SetSubtitleTrack { id: None }));
        let c: PlayerCommand =
            serde_json::from_str(r#"{"type":"set_on_top","onTop":true}"#).unwrap();
        assert!(matches!(c, PlayerCommand::SetOnTop { on_top: true }));
        let c: PlayerCommand =
            serde_json::from_str(r#"{"type":"set_hwdec","hwdec":"auto-safe"}"#).unwrap();
        assert!(matches!(
            c,
            PlayerCommand::SetHwdec {
                hwdec: HwDecode::AutoSafe
            }
        ));
    }
}

/// Linux positions its video area in CSS coordinates. Android moves its existing
/// surface in physical pixels relative to the WebView, or restores full size.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn set_video_area(area: Option<crate::video_area::Area>) -> CommandResult<()> {
    crate::android::set_video_area(area)
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
pub fn set_video_area(
    window: tauri::WebviewWindow,
    video: State<'_, crate::video_area::VideoArea>,
    area: Option<crate::video_area::Area>,
) {
    let placement = area.and_then(|a| {
        let scale = window.scale_factor().ok()?;
        let inner = window.inner_size().ok()?;
        crate::video_area::place(a, scale, (inner.width, inner.height))
    });
    video.set(placement);
}

/// Whether embedded video can show inside this window on Linux.
#[tauri::command]
pub fn video_area_available(window: tauri::WebviewWindow) -> bool {
    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        if window.state::<crate::video_area::VideoArea>().is_wayland() {
            return true;
        }
    }
    crate::playback::x11_parent(&window).is_some()
}

#[tauri::command]
pub async fn stream_segments(
    state: State<'_, AppState>,
    imdb: String,
    episode: Option<(u32, u32)>,
) -> CommandResult<Option<kinora_network::segments::Segments>> {
    if !state.settings.read().await.metadata.online_lookup {
        return Ok(None);
    }
    Ok(kinora_network::segments::lookup(&imdb, episode).await)
}
