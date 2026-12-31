//! Match output to the built-in player on Android TV. JNI and mpv calls
//! stay off the UI and player event threads. Only the latest request matters.
mod window;

use super::{AppHandle, Manager, PlaybackService, PlaybackSnapshot, Player, call, json};
use crate::AppState;
use kinora_core::settings::PlaybackSettings;
use kinora_playback::tv::{Capabilities, Target, Transfer, Video};
use kinora_playback::{PlaybackResult, PlayerConfig};
use std::sync::OnceLock;
use tokio::sync::watch;

static VIDEO: OnceLock<watch::Sender<Video>> = OnceLock::new();

fn capabilities(prefs: &PlaybackSettings) -> Capabilities {
    call("tv_output", json!({}))
        .ok()
        .and_then(|v| serde_json::from_value::<Capabilities>(v).ok())
        .unwrap_or_default()
        .allowed(prefs)
}

pub(crate) fn configure(mut config: PlayerConfig, prefs: &PlaybackSettings) -> PlayerConfig {
    if VIDEO.get().is_some() {
        config.tv = Some(capabilities(prefs));
    }
    config
}

pub(super) fn attach(player: &Player, surface: &super::Surface) -> PlaybackResult<()> {
    let attach = || player.attach_surface(super::pointer(surface), surface.width, surface.height);
    match attach() {
        Err(_) if VIDEO.get().is_some() && player.use_default_egl().is_ok() => attach(),
        result => result,
    }
}

pub(super) fn observe(snapshot: &PlaybackSnapshot) {
    if let Some(tx) = VIDEO.get() {
        let video = Video::from(snapshot);
        tx.send_if_modified(|previous| {
            let changed = *previous != video;
            *previous = video;
            changed
        });
    }
}

/// A new surface or hotplug can change capabilities even for the same file.
pub(crate) fn refresh() {
    if let Some(tx) = VIDEO.get() {
        tx.send_modify(|_| {});
    }
}

#[derive(Clone, Copy, Default)]
struct Applied {
    layout: Option<&'static str>,
    target: Option<Target>,
}

impl Applied {
    fn apply(mut self, app: &AppHandle, video: Video, prefs: &PlaybackSettings) -> Self {
        let rate = if prefs.tv_match_frame_rate {
            video.millihertz
        } else {
            0
        };
        let _ = call("tv_rate", json!({"millihertz": rate}));
        let caps = capabilities(prefs);
        let result = app.state::<PlaybackService>().with_player(|p| {
            if self.layout != Some(caps.layout()) {
                let audio = p.set_tv_audio(caps);
                if audio.is_err() {
                    tracing::warn!("TV audio layout unavailable, reverting to stereo");
                    p.set_tv_audio(Capabilities::default())?;
                    self.layout = Some("stereo");
                } else {
                    self.layout = Some(caps.layout());
                }
            }

            // mpv can recreate EGL on a resize. Reconfirm the window even
            // when the colour target hasn't changed.
            let mut target = caps.target(video);
            if !window::signal(target.transfer) && target.transfer != Transfer::Sdr {
                target = Target::default();
                window::signal(Transfer::Sdr);
            }
            if self.target != Some(target) {
                if p.set_tv_target(target).is_err() {
                    window::signal(Transfer::Sdr);
                    target = Target::default();
                    p.set_tv_target(target)?;
                }
                self.target = Some(target);
            }
            Ok(())
        });
        if result.is_err() {
            Self::default()
        } else {
            self
        }
    }
}

pub(super) fn start(app: AppHandle) {
    if std::env::var("KINORA_TV").as_deref() != Ok("1") {
        return;
    }
    let (tx, mut rx) = watch::channel(Video::default());
    if VIDEO.set(tx).is_err() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut applied = Applied::default();
        while rx.changed().await.is_ok() {
            let prefs = app
                .state::<AppState>()
                .settings
                .read()
                .await
                .playback
                .clone();
            let video = *rx.borrow_and_update();
            let handle = app.clone();
            applied =
                tauri::async_runtime::spawn_blocking(move || applied.apply(&handle, video, &prefs))
                    .await
                    .unwrap_or_default();
        }
    });
}
