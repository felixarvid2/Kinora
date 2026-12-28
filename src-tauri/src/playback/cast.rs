use std::net::Ipv4Addr;

use kinora_cast::{Control, Movie, SessionEnd, Status, Subtitles};
use kinora_playback::TrackKind;
use tokio::sync::mpsc;

use super::*;

pub(super) struct Casting {
    pub snapshot: PlaybackSnapshot,
    tx: mpsc::Sender<Control>,
    cancel_load: tokio::sync::watch::Sender<bool>,
    pub finished: Option<CastTarget>,
}

#[derive(Serialize)]
pub(super) struct CastTarget {
    address: Ipv4Addr,
    name: String,
    quality: kinora_cast::Quality,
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

// Keep the grant alive exactly as long as this receiver is using it.
// A phone-only session, external subtitle or unsupported audio mix uses
// the original relay without ever sending its source to the server.
async fn start_delivery(
    app: &AppHandle,
    location: &str,
    movie: &Movie,
    media: &kinora_cast::Media,
    address: Ipv4Addr,
    try_server: bool,
) -> CommandResult<(kinora_cast::Session, Option<crate::remote::CastGrant>)> {
    let progress = |phase: &'static str| {
        let _ = app.emit("cast-progress", phase);
    };
    if try_server
        && location.starts_with("http")
        && location.contains("/api/items/")
        && media.quality == kinora_cast::Quality::Auto
        && media.audio_delay == 0.
        && movie.subtitles.as_ref().is_none_or(|s| s.index.is_some())
    {
        let target = serde_json::json!({
            "receiver":address,"durationMs":(media.duration.unwrap_or_default()*1000.).round() as u64,
            "audio":media.audio_index, "subtitle":movie.subtitles.as_ref().and_then(|s|s.index),
            "delayMs":movie.subtitles.as_ref().map_or(0,|s|(s.delay*1000.).round() as i64)
        });
        let remote = app.state::<crate::remote::RemoteService>();
        let state = app.state::<AppState>();
        if let Ok(Some(grant)) = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            remote.cast_grant(&state.db, location, &target),
        )
        .await
        {
            progress("server");
            if let Ok(session) = movie
                .cast_from_server(address, &grant.base(), media.duration, progress)
                .await
            {
                return Ok((session, Some(grant)));
            }
            progress("phone");
        }
    }
    movie
        .cast_with_progress(address, media.clone(), progress)
        .await
        .map(|session| (session, None))
        .map_err(|e| invalid(&e.to_string()))
}

impl PlaybackService {
    pub fn cast_control(&self, control: Control) -> CommandResult<()> {
        let inner = self.lock();
        let cast = inner
            .cast
            .as_ref()
            .ok_or_else(|| invalid("No active Chromecast"))?;
        if matches!(control, Control::Stop) {
            // During LOAD the session is not consuming commands. Only Stop
            // or dropping the player may cancel it. Leave other controls queued.
            cast.cancel_load.send_replace(true);
        }
        cast.tx
            .try_send(control)
            .map_err(|_| invalid("Chromecast is busy"))
    }

    pub fn cast_subtitle(&self, id: Option<i64>) -> CommandResult<()> {
        let inner = self.lock();
        let cast = inner
            .cast
            .as_ref()
            .ok_or_else(|| invalid("No active Chromecast"))?;
        if cast.snapshot.subtitle_track == id {
            return Ok(());
        }
        let mut next = cast.snapshot.clone();
        next.subtitle_track = id;
        selected_subtitles(&next, "")?;
        cast.tx
            .try_send(Control::Subtitle(id))
            .map_err(|_| invalid("Chromecast is busy"))
    }

    pub async fn cast(
        &self,
        app: AppHandle,
        address: Ipv4Addr,
        name: String,
        location: String,
        quality: kinora_cast::Quality,
        autoplay: bool,
    ) -> CommandResult<()> {
        let (tx, mut rx) = mpsc::channel(32);
        let token = tx.downgrade();
        let (cancel_load, mut cancelled) = tokio::sync::watch::channel(false);
        let (mut movie, mut media) = {
            let mut inner = self.lock();
            if inner.cast.is_some() || inner.transcoded.is_some() {
                return Err(invalid("Cannot cast this session"));
            }
            let player = inner
                .player
                .as_ref()
                .ok_or_else(|| invalid("Nothing is playing"))?;
            let mut snapshot = player.snapshot();
            if snapshot.checking_resume || snapshot.resume_review.is_some() {
                return Err(invalid("Confirm the resume position before casting"));
            }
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
                audio_delay: snapshot.audio_delay,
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
            if media.alternate_audio && media.audio_index.is_none() {
                return Err(invalid("Cannot identify the selected audio track"));
            }
            if media.quality == kinora_cast::Quality::Original
                && (media.alternate_audio || media.audio_delay != 0.)
            {
                return Err(invalid(
                    "Choose Automatic to keep your audio track and timing.",
                ));
            }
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
                paused: snapshot.paused && !autoplay,
            };
            player.pause().map_err(|e| invalid(&e.to_string()))?;
            snapshot.cast_device = Some(name.clone());
            snapshot.buffering = true;
            snapshot.cache_seconds = None;
            inner.cast = Some(Casting {
                snapshot,
                tx,
                cancel_load,
                finished: None,
            });
            (movie, media)
        };
        // The first seek can outlive the display timeout. Start the
        // Android relay lease without dismissing the cancellable dialog.
        #[cfg(target_os = "android")]
        if let Some(snapshot) = self.snapshot() {
            crate::android::show_playing(&app, &snapshot);
        }
        let session = tokio::select! {
            result = start_delivery(&app,&location,&movie,&media,address,true) => result,
            _ = cancelled.changed() => Err(invalid("Casting cancelled")),
        };
        let (session, mut grant) = match session {
            Ok(session) => session,
            Err(error) => {
                self.end_cast(&app, &token, true);
                return Err(error);
            }
        };
        self.cast_status(&app, &token, session.status);
        tauri::async_runtime::spawn(async move {
            let service = app.state::<PlaybackService>();
            let mut session = session;
            let mut retried = false;
            let error = loop {
                let retry_format =
                    media.quality == kinora_cast::Quality::Auto && session.can_retry_format();
                let outcome = session
                    .run_until(
                        &mut rx,
                        async {
                            let _ = cancelled.changed().await;
                        },
                        |s| service.cast_status(&app, &token, s),
                    )
                    .await;
                let selection =
                    match outcome {
                        Ok(SessionEnd::Stopped) => break None,
                        Ok(SessionEnd::Finished) => {
                            let mut inner = service.lock();
                            let Some(cast) = inner.cast.as_mut().filter(|c| {
                                token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx))
                            }) else {
                                return;
                            };
                            cast.finished = Some(CastTarget {
                                address,
                                name,
                                quality,
                            });
                            cast.snapshot.position =
                                cast.snapshot.duration.unwrap_or(cast.snapshot.position);
                            // Let mpv end the local session exactly once, including its history write.
                            if inner.player.as_ref().is_some_and(|p| p.stop().is_ok()) {
                                return;
                            }
                            break None;
                        }
                        Ok(SessionEnd::Subtitle(id)) => Some(id),
                        Err(_) if grant.is_some() => {
                            // Fall back once at the last confirmed TV position.
                            grant.take();
                            None
                        }
                        Err(e) if retry_format && e.is::<kinora_cast::LoadRejected>() => {
                            media.quality = kinora_cast::Quality::Mobile;
                            None
                        }
                        Err(e)
                            if !retried
                                && (e.is::<std::io::Error>()
                                    || e.to_string().contains("stopped responding")) =>
                        {
                            retried = true;
                            None
                        }
                        Err(e) => break Some(e.to_string()),
                    };
                let snapshot = {
                    let mut inner = service.lock();
                    let Some(cast) = inner
                        .cast
                        .as_mut()
                        .filter(|c| token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx)))
                    else {
                        return;
                    };
                    cast.snapshot.buffering = true;
                    cast.snapshot.cache_seconds = None;
                    cast.snapshot.clone()
                };
                movie.position = snapshot.position;
                movie.paused = snapshot.paused;
                let mut next = snapshot.clone();
                if let Some(id) = selection {
                    next.subtitle_track = id;
                    match selected_subtitles(&next, &movie.source) {
                        Ok(sub) => movie.subtitles = sub,
                        Err(e) => break Some(e.to_string()),
                    }
                }
                if selection.is_none() {
                    let _ = app.emit("cast-retrying", ());
                }
                publish(&app, &service.inner, snapshot);
                let try_server = grant.take().is_some() && selection.is_some();
                let restart = start_delivery(&app, &location, &movie, &media, address, try_server);
                (session, grant) = tokio::select! {
                    result = restart => match result {
                        Ok(s) => s,
                        Err(e) => break Some(e.to_string()),
                    },
                    _ = cancelled.changed() => break None,
                };
                if let Some(id) = selection {
                    let mut inner = service.lock();
                    let Some(cast) = inner
                        .cast
                        .as_mut()
                        .filter(|c| token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx)))
                    else {
                        return;
                    };
                    cast.snapshot.subtitle_track = id;
                    if let Some(p) = &inner.player {
                        let _ = p.set_subtitle_track(id);
                    }
                }
                service.cast_status(&app, &token, session.status);
            };
            if service.end_cast(&app, &token, false)
                && let Some(message) = error
            {
                let _ = app.emit("cast-failed", message);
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
            s.cache_seconds = status.ready_seconds;
            s.paused = status.paused;
            s.volume = status.volume;
            s.muted = status.muted;
            s.speed = 1.;
            s.clone()
        };
        if status.recovering {
            let _ = app.emit("cast-retrying", ());
        }
        if status.subtitle_warning {
            let _ = app.emit("cast-subtitles-missing", ());
        }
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
            // A failed handoff must never restart sound on the phone.
            // Keep the original local position when the TV never started.
            let _ = player.pause();
            if !failed {
                let _ = player.seek_to(cast.snapshot.position);
            }
            // The seek is asynchronous. A paused checkpoint must already
            // reflect the TV, even before mpv reports the updated playhead.
            let mut snapshot = player.snapshot();
            if !failed {
                snapshot.position = cast.snapshot.position;
            }
            snapshot.paused = true;
            snapshot
        };
        publish(app, &self.inner, snapshot);
        true
    }
}
