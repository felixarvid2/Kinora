use std::net::Ipv4Addr;

use kinora_cast::{Control, Movie, Status, Subtitles};
use kinora_playback::TrackKind;
use tokio::sync::mpsc;

use super::*;

pub(super) struct Casting {
    pub snapshot: PlaybackSnapshot,
    tx: mpsc::Sender<Control>,
}

fn invalid(message: &str) -> CommandError {
    CommandError::Playback(message.into())
}

fn selected_subtitles(s: &PlaybackSnapshot, source: &str) -> CommandResult<Option<Subtitles>> {
    let Some(id) = s.subtitle_track else {
        return Ok(None);
    };
    let track = s
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
        .ok_or_else(|| invalid("The selected subtitle track is not ready"))?;
    let (source, index) = if track.external {
        (
            track
                .external_filename
                .clone()
                .ok_or_else(|| invalid("Cannot locate the selected subtitle file"))?,
            None,
        )
    } else {
        (
            source.to_string(),
            Some(
                track
                    .ff_index
                    .ok_or_else(|| invalid("Cannot identify the embedded subtitle track"))?,
            ),
        )
    };
    Ok(Some(Subtitles {
        source,
        index,
        language: track.language.clone().unwrap_or_else(|| "und".into()),
        delay: s.subtitle_delay,
    }))
}

impl PlaybackService {
    pub fn cast_control(&self, control: Control) -> CommandResult<()> {
        let inner = self.lock();
        let cast = inner
            .cast
            .as_ref()
            .ok_or_else(|| invalid("No active Chromecast"))?;
        cast.tx
            .try_send(control)
            .map_err(|_| invalid("Chromecast is busy"))
    }

    pub async fn cast(
        &self,
        app: AppHandle,
        address: Ipv4Addr,
        name: String,
        location: String,
        quality: kinora_cast::Quality,
    ) -> CommandResult<()> {
        let (tx, mut rx) = mpsc::channel(32);
        let token = tx.downgrade();
        let (movie, media) = {
            let mut inner = self.lock();
            if inner.cast.is_some() || inner.transcoded.is_some() {
                return Err(invalid("Cannot cast this session"));
            }
            let player = inner
                .player
                .as_ref()
                .ok_or_else(|| invalid("Nothing is playing"))?;
            let mut snapshot = player.snapshot();
            let source = inner
                .source
                .as_ref()
                .filter(|(key, _)| *key == location && snapshot.location.as_ref() == Some(key))
                .map(|(_, source)| source.url().to_owned())
                .ok_or_else(|| invalid("The movie changed"))?;
            if !snapshot.has_video || snapshot.idle {
                return Err(invalid("No video is playing"));
            }
            let selected = |kind, id| {
                snapshot
                    .tracks
                    .iter()
                    .find(|t| t.kind == kind && Some(t.id) == id)
            };
            let video = selected(TrackKind::Video, snapshot.video_track);
            let audio = selected(TrackKind::Audio, snapshot.audio_track);
            let media = kinora_cast::Media {
                quality,
                video: video
                    .and_then(|t| t.codec.clone())
                    .or_else(|| snapshot.video_codec.clone())
                    .unwrap_or_default(),
                pixel_format: snapshot.pixel_format.clone(),
                width: snapshot.width.unwrap_or_default(),
                height: snapshot.height.unwrap_or_default(),
                video_index: video.and_then(|t| t.ff_index),
                audio_index: audio.and_then(|t| t.ff_index),
                audio: audio.and_then(|t| t.codec.clone()),
                channels: audio.and_then(|t| t.channels),
                alternate_audio: audio.is_some_and(|t| {
                    snapshot
                        .tracks
                        .iter()
                        .find(|x| x.kind == TrackKind::Audio)
                        .is_some_and(|a| a.id != t.id)
                }),
                duration: snapshot.duration,
                cache: app.state::<AppState>().paths.root().join("cache/cast"),
            };
            let movie = Movie {
                subtitles: selected_subtitles(&snapshot, &source)?,
                source,
                title: inner
                    .queue
                    .current()
                    .and_then(|e| e.given_title())
                    .or_else(|| snapshot.media_title.clone().filter(|t| !is_url(t)))
                    .unwrap_or_else(|| "Kinora".into()),
                position: snapshot.position,
                paused: snapshot.paused,
            };
            player.pause().map_err(|e| invalid(&e.to_string()))?;
            snapshot.cast_device = Some(name);
            snapshot.buffering = true;
            inner.cast = Some(Casting { snapshot, tx });
            (movie, media)
        };
        let session = tokio::select! {
            result = movie.cast_with_progress(address, media, |phase| { let _ = app.emit("cast-progress", phase); }) => result.map_err(|e| invalid(&e.to_string())),
            _ = rx.recv() => Err(invalid("Casting cancelled")),
        };
        let session = match session {
            Ok(session) => session,
            Err(error) => {
                self.end_cast(&app, &token, true);
                return Err(error);
            }
        };
        self.cast_status(&app, &token, session.status);
        tauri::async_runtime::spawn(async move {
            let service = app.state::<PlaybackService>();
            let result = session
                .run(rx, |s| service.cast_status(&app, &token, s))
                .await;
            if service.end_cast(&app, &token, false)
                && let Err(error) = result
            {
                let _ = app.emit(
                    ERROR_EVENT,
                    serde_json::json!({"location":location,"message":error.to_string()}),
                );
            }
        });
        Ok(())
    }

    fn cast_status(&self, app: &AppHandle, token: &mpsc::WeakSender<Control>, status: Status) {
        let snapshot = {
            let mut inner = self.lock();
            let Some(cast) = inner
                .cast
                .as_mut()
                .filter(|c| token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx)))
            else {
                return;
            };
            let s = &mut cast.snapshot;
            s.position = status.position;
            s.buffering = status.buffering;
            s.paused = status.paused;
            s.volume = status.volume;
            s.muted = status.muted;
            s.speed = 1.;
            s.clone()
        };
        publish(app, &self.inner, snapshot);
    }

    fn end_cast(&self, app: &AppHandle, token: &mpsc::WeakSender<Control>, failed: bool) -> bool {
        let snapshot = {
            let mut inner = self.lock();
            let Some(cast) = inner
                .cast
                .take_if(|c| token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx)))
            else {
                return false;
            };
            let Some(player) = &inner.player else {
                return false;
            };
            if failed {
                if !cast.snapshot.paused {
                    let _ = player.play();
                }
            } else {
                // Leave the local player paused at the TV's position.
                let _ = player.seek_to(cast.snapshot.position);
            }
            // The seek is asynchronous. A paused checkpoint must already
            // reflect the TV, even before mpv reports the updated playhead.
            let mut snapshot = player.snapshot();
            if !failed {
                snapshot.position = cast.snapshot.position;
                snapshot.paused = true;
            }
            snapshot
        };
        publish(app, &self.inner, snapshot);
        true
    }
}
