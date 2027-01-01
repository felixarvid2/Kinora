use std::net::Ipv4Addr;

use kinora_cast::{Control, Movie, SessionEnd, Status, Subtitles};
use kinora_playback::TrackKind;
use tokio::sync::mpsc;

use super::*;
use crate::remote::StreamServer;

pub(super) struct Casting {
    pub snapshot: PlaybackSnapshot,
    tx: mpsc::Sender<Control>,
    cancel_load: tokio::sync::watch::Sender<bool>,
    pub finished: Option<CastTarget>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CastTarget {
    address: Ipv4Addr,
    name: String,
    quality: kinora_cast::Quality,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_server: Option<StreamServer>,
}

struct CastInput {
    movie: Movie,
    media: kinora_cast::Media,
    stream: StreamSource,
    audio_language: Option<String>,
    burn_in: bool,
}

// The preview and actual LOAD use identical source and track validation.
// Re-read the snapshot when casting in case the viewer changed tracks.
fn cast_input(
    inner: &Inner,
    snapshot: &PlaybackSnapshot,
    app: &AppHandle,
    location: &str,
    quality: kinora_cast::Quality,
    destination: Option<&str>,
    mut receiver: kinora_cast::Receiver,
) -> CommandResult<CastInput> {
    if snapshot.checking_resume || snapshot.resume_review.is_some() {
        return Err(invalid("Confirm the resume position before casting"));
    }
    let stream = inner
        .source
        .as_ref()
        .filter(|(key, _)| key == location && snapshot.location.as_ref() == Some(key))
        .map(|(_, source)| source.clone())
        .ok_or_else(|| invalid("The movie changed"))?;
    let source = stream.url().to_owned();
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
        audio_index: cast_audio_index(
            inner.transcoded.is_some(),
            destination,
            audio.and_then(|t| t.ff_index),
        )?,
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
        copy_only: false,
        extra_reserve: false,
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
    let audio_language = audio.and_then(|t| t.language.clone());
    let burn_in = picture_track(snapshot);
    if burn_in
        && (destination.is_none()
            || selected(TrackKind::Subtitle, snapshot.subtitle_track).is_some_and(|t| t.external)
            || snapshot.subtitle_delay.abs() > 10.)
    {
        return Err(invalid(
            "Picture subtitles require an embedded track, Kinora Server and a delay of at most 10 seconds.",
        ));
    }
    receiver.tracks = track_menu(snapshot);
    let movie = Movie {
        receiver: receiver.validated(snapshot.duration),
        subtitles: selected_subtitles(snapshot, &source)?,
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
    Ok(CastInput {
        movie,
        media,
        stream,
        audio_language,
        burn_in,
    })
}

struct Origin {
    location: String,
    stream: StreamSource,
    choice: Option<StreamServer>,
    audio_language: Option<String>,
    burn_in: bool,
    following: Vec<String>,
}

impl Origin {
    async fn handoff(
        &self,
        app: &AppHandle,
        choice: &StreamServer,
        movie: &Movie,
        media: &kinora_cast::Media,
        address: Ipv4Addr,
    ) -> CommandResult<String> {
        if media.quality != kinora_cast::Quality::Auto || media.audio_delay.abs() > 10. {
            return Err(invalid(
                "Use Automatic and an audio delay of at most 10 seconds for server playback.",
            ));
        }
        let source = if choice.kind == "library" {
            None
        } else {
            Some(
                self.stream
                    .cast_descriptor(app)
                    .await
                    .ok_or_else(|| invalid("This source requires playback from this device"))?,
            )
        };
        let sub = movie.subtitles.as_ref();
        let external = if let Some(sidecar) = sub.filter(|s| s.index.is_none()) {
            let mut plain = sidecar.clone();
            plain.delay = 0.;
            let bytes = tokio::time::timeout(Duration::from_secs(12), plain.webvtt())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| invalid("This subtitle requires casting from this device."))?;
            Some(bytes.replace("\r\n", "\n"))
        } else {
            None
        };
        let mut target = serde_json::json!({
            "receiver": address, "durationMs": (media.duration.unwrap_or_default()*1000.).round() as u64,
            "audio": media.audio_index, "subtitle": sub.and_then(|s|s.index),
            "delayMs": sub.map_or(0, |s| (s.delay*1000.).round() as i64),
            "audioDelayMs": (media.audio_delay*1000.).round() as i64,
        });
        // Older servers reject unknown fields. Preserve their wire format
        // for every movie that does not need the new renderer.
        if self.burn_in {
            target["burnIn"] = true.into();
        }
        let title = (!movie.title.contains(['/', '\\', '?', '=', '@', '#'])
            && movie.title.len() <= 300)
            .then_some(&movie.title);
        let mut request = serde_json::json!({
            "target":target, "source":source, "positionMs":(movie.position*1000.).round() as u64,
            "height":handoff_height(&choice.kind, media.height), "paused":movie.paused, "title":title,
            "language":sub.map(|s|kinora_core::language::canonical(&s.language)),
            "audioLanguage":self.audio_language.as_deref().map(kinora_core::language::canonical), "externalVtt":external,
        });
        if choice.kind == "rd" && (choice.renew || choice.auto_next) {
            let StreamSource::Debrid(stream, replay) = &self.stream else {
                return Err(invalid("RD+ permission applies only to a cloud video"));
            };
            let (transfer, file) = match replay {
                StreamReplay::Debrid { id, file_id, .. } => (Some(id), Some(file_id)),
                StreamReplay::Stremio { cached: true, .. } => (None, None),
                _ => return Err(invalid("RD+ permission applies only to a cloud video")),
            };
            request["delegation"] = serde_json::json!({
                "identity":stream.cast_identity(),
                "renew":choice.renew, "next":choice.auto_next,
                "transfer":transfer,"file":file
            });
        }
        if movie.receiver.enabled() {
            request["presentation"] = serde_json::json!(movie.receiver);
        }
        if choice.auto_next
            && !self.following.is_empty()
            && choice.kind == "library"
            && app
                .state::<AppState>()
                .settings
                .read()
                .await
                .playback
                .preload_stream_episodes
        {
            request["preload"] = true.into();
        }
        app.state::<crate::remote::RemoteService>()
            .hand_off(
                &app.state::<AppState>().db,
                choice,
                &self.location,
                &self.following,
                request,
            )
            .await
    }
}

impl StreamSource {
    fn cast_kind(&self) -> Option<&'static str> {
        match self {
            Self::Debrid(
                stream,
                StreamReplay::Debrid { .. } | StreamReplay::Stremio { cached: true, .. },
            ) if stream.cast_link().is_some() => Some("rd"),
            Self::Direct(url, _) if url.starts_with("http://127.0.0.1:") && url.contains("/t/") => {
                Some("torrent")
            }
            _ => None,
        }
    }

    async fn cast_descriptor(&self, app: &AppHandle) -> Option<serde_json::Value> {
        match (self.cast_kind()?, self) {
            ("rd", Self::Debrid(stream, _)) => {
                Some(serde_json::json!({"kind":"rd","link":stream.cast_link()?}))
            }
            ("torrent", Self::Direct(url, _)) => {
                let torrent = app
                    .state::<kinora_torrent::TorrentService>()
                    .cast_source(url)
                    .await?;
                Some(serde_json::json!({"kind":"torrent","torrent":torrent}))
            }
            _ => None,
        }
    }
}

fn invalid(message: &str) -> CommandError {
    CommandError::Playback(message.into())
}

// Automatic library playback reopens the original on the server. The
// height of the phone's preview must not cap the TV or later queue items.
// RD and torrent streams still need the source height for the encoder.
fn handoff_height(kind: &str, height: i64) -> Option<i64> {
    (kind != "library" && height > 0).then_some(height)
}

// A height-limited library stream contains the original first audio
// stream remuxed into HLS. Its new FFmpeg index is meaningless in the
// source file. Only the owning server can reopen that file at movie time.
fn cast_audio_index(
    transcoded: bool,
    destination: Option<&str>,
    selected: Option<u32>,
) -> CommandResult<Option<u32>> {
    match (transcoded, destination) {
        (false, _) => Ok(selected),
        (true, Some("library")) => Ok(None), // 0:a:0? on both ends
        (true, _) => Err(invalid(
            "Choose Automatic and the paired library server to cast this reduced-quality stream.",
        )),
    }
}

fn picture_track(s: &PlaybackSnapshot) -> bool {
    s.tracks.iter().any(|t| {
        t.kind == TrackKind::Subtitle
            && Some(t.id) == s.subtitle_track
            && t.codec.as_deref().is_some_and(kinora_cast::bitmap_subtitle)
    })
}

#[derive(Clone, Copy)]
enum Switch {
    Quality(kinora_cast::Quality),
    Audio(i64),
    Text(Option<i64>),
}

fn track_menu(s: &PlaybackSnapshot) -> Vec<kinora_cast::TrackChoice> {
    s.tracks
        .iter()
        .filter_map(|t| {
            let audio = t.kind == TrackKind::Audio;
            let selected = match t.kind {
                TrackKind::Audio if t.ff_index.is_some() && !t.external => s.audio_track,
                TrackKind::Subtitle
                    if (t.external_filename.is_some() || t.ff_index.is_some())
                        && !t.codec.as_deref().is_some_and(kinora_cast::bitmap_subtitle) =>
                {
                    s.subtitle_track
                }
                _ => return None,
            };
            Some(kinora_cast::TrackChoice {
                audio,
                id: t.id,
                language: kinora_core::language::canonical(t.language.as_deref().unwrap_or("und")),
                selected: selected == Some(t.id),
                hearing_impaired: t.hearing_impaired,
                forced: t.forced,
            })
        })
        .collect()
}

fn switch_audio(
    s: &mut PlaybackSnapshot,
    media: &mut kinora_cast::Media,
    id: i64,
) -> CommandResult<()> {
    let track = s
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio && !t.external && t.id == id && t.ff_index.is_some())
        .ok_or_else(|| invalid("This audio track cannot be sent to the TV."))?;
    media.audio_index = track.ff_index;
    media.audio = track.codec.clone();
    media.channels = track.channels;
    media.alternate_audio = s
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .is_some_and(|t| t.id != id);
    if media.alternate_audio && media.quality == kinora_cast::Quality::Original {
        media.quality = kinora_cast::Quality::Auto;
    }
    s.audio_track = Some(id);
    Ok(())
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
struct DeliveryError {
    message: CommandError,
    rejected: bool,
}

fn publish_route(
    app: &AppHandle,
    address: Ipv4Addr,
    session: &kinora_cast::Session,
    quality: kinora_cast::Quality,
) {
    let _ = app.emit(
        "cast-route",
        (address, session.route(), session.effective_quality(quality)),
    );
}

fn can_relay(movie: &Movie, media: &kinora_cast::Media) -> bool {
    media.quality == kinora_cast::Quality::Auto
        && media.audio_delay == 0.
        && movie.subtitles.as_ref().is_none_or(|s| s.index.is_some())
}

fn library_stream(location: &str) -> bool {
    location.starts_with("http") && location.contains("/api/items/")
}

async fn start_delivery(
    app: &AppHandle,
    origin: &Origin,
    movie: &Movie,
    media: &kinora_cast::Media,
    address: Ipv4Addr,
    try_server: bool,
) -> Result<(kinora_cast::Session, Option<crate::remote::CastGrant>), DeliveryError> {
    let progress = |phase: &'static str| {
        let _ = app.emit("cast-progress", phase);
    };
    let stream = origin.choice.as_ref();
    if try_server
        && (library_stream(&origin.location) || stream.is_some())
        && can_relay(movie, media)
    {
        let target = serde_json::json!({
            "receiver":address,"durationMs":(media.duration.unwrap_or_default()*1000.).round() as u64,
            "audio":media.audio_index, "subtitle":movie.subtitles.as_ref().and_then(|s|s.index),
            "delayMs":movie.subtitles.as_ref().map_or(0,|s|(s.delay*1000.).round() as i64)
        });
        let remote = app.state::<crate::remote::RemoteService>();
        let state = app.state::<AppState>();
        progress("server");
        let open = async {
            if let Some(choice) = stream {
                let source = origin.stream.cast_descriptor(app).await?;
                let request = serde_json::json!({"target":target,"source":source,
                    "positionMs":(movie.position*1000.).round() as u64,"height":media.height,
                    "language":movie.subtitles.as_ref().map(|s|&s.language)});
                remote.cast_stream_grant(&state.db, choice, &request).await
            } else {
                remote
                    .cast_grant(&state.db, &origin.location, &target)
                    .await
            }
        };
        if let Ok(Some(grant)) = tokio::time::timeout(
            Duration::from_secs(if stream.is_some() { 14 } else { 4 }),
            open,
        )
        .await
            && let Ok(session) = movie
                .cast_from_server(
                    address,
                    &grant.base(),
                    media.duration,
                    stream.is_some(),
                    progress,
                )
                .await
        {
            return Ok((session, Some(grant)));
        }
        progress("phone");
    }
    movie
        .cast_with_progress(address, media.clone(), progress)
        .await
        .map(|session| (session, None))
        .map_err(|e| DeliveryError {
            message: invalid(&e.to_string()),
            rejected: e.is::<kinora_cast::LoadRejected>(),
        })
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

    pub fn cast_quality(&self, location: &str, quality: kinora_cast::Quality) -> CommandResult<()> {
        let inner = self.lock();
        let cast = inner
            .cast
            .as_ref()
            .filter(|c| {
                c.snapshot.location.as_deref() == Some(location)
                    && !c.snapshot.buffering
                    && c.snapshot.cast_server.is_none()
            })
            .ok_or_else(|| invalid("No active device cast"))?;
        if quality == kinora_cast::Quality::Original {
            return Err(invalid(
                "Choose Automatic to keep your audio track and timing.",
            ));
        }
        cast.tx
            .try_send(Control::Quality(quality))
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
        if picture_track(&next) {
            return Err(invalid(
                "Choose this picture subtitle before casting from Kinora Server.",
            ));
        }
        selected_subtitles(&next, "")?;
        cast.tx
            .try_send(Control::Subtitle(id))
            .map_err(|_| invalid("Chromecast is busy"))
    }

    pub fn cast_audio(&self, id: i64) -> CommandResult<()> {
        let inner = self.lock();
        let cast = inner
            .cast
            .as_ref()
            .ok_or_else(|| invalid("No active Chromecast"))?;
        if cast.snapshot.audio_track == Some(id) {
            return Ok(());
        }
        if !track_menu(&cast.snapshot)
            .iter()
            .any(|t| t.audio && t.id == id)
        {
            return Err(invalid("This audio track cannot be sent to the TV."));
        }
        cast.tx
            .try_send(Control::Audio(id))
            .map_err(|_| invalid("Chromecast is busy"))
    }

    pub async fn cast_stream_kind(
        &self,
        location: &str,
        torrents: &kinora_torrent::TorrentService,
    ) -> Option<&'static str> {
        let source = self
            .lock()
            .source
            .as_ref()
            .filter(|(key, _)| key == location)?
            .1
            .clone();
        let kind = source.cast_kind()?;
        if kind == "torrent" && !torrents.can_cast(source.url()).await {
            return None;
        }
        Some(kind)
    }

    pub async fn cast_preview(
        &self,
        app: &AppHandle,
        location: &str,
        quality: kinora_cast::Quality,
        destination: Option<&str>,
        receiver: kinora_cast::Receiver,
    ) -> CommandResult<&'static str> {
        let input = {
            let inner = self.lock();
            let snapshot = inner
                .player
                .as_ref()
                .ok_or_else(|| invalid("Nothing is playing"))?
                .snapshot();
            cast_input(
                &inner,
                &snapshot,
                app,
                location,
                quality,
                destination,
                receiver,
            )?
        };
        if destination.is_some()
            || (library_stream(location) && can_relay(&input.movie, &input.media))
        {
            return Ok("server");
        }
        input
            .movie
            .preview(&input.media)
            .await
            .map_err(|e| invalid(&e.to_string()))
    }

    pub async fn cast(
        &self,
        app: AppHandle,
        address: Ipv4Addr,
        name: String,
        location: String,
        options: (
            kinora_cast::Quality,
            bool,
            Option<StreamServer>,
            kinora_cast::Receiver,
        ),
    ) -> CommandResult<()> {
        if !kinora_cast::local(address) {
            return Err(invalid("Enter the Chromecast's local IPv4 address"));
        }
        let (quality, autoplay, choice, receiver) = options;
        let (tx, mut rx) = mpsc::channel(32);
        let token = tx.downgrade();
        let (cancel_load, mut cancelled) = tokio::sync::watch::channel(false);
        let (mut movie, mut media, origin) = {
            let mut inner = self.lock();
            if inner.cast.is_some() {
                return Err(invalid("Cannot cast this session"));
            }
            let player = inner
                .player
                .as_ref()
                .ok_or_else(|| invalid("Nothing is playing"))?;
            let mut snapshot = player.snapshot();
            let CastInput {
                mut movie,
                media,
                stream,
                audio_language,
                burn_in,
            } = cast_input(
                &inner,
                &snapshot,
                &app,
                &location,
                quality,
                choice.as_ref().map(|server| server.kind.as_str()),
                receiver,
            )?;
            movie.paused &= !autoplay;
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
            (
                movie,
                media,
                Origin {
                    location,
                    stream,
                    choice,
                    audio_language,
                    burn_in,
                    following: inner
                        .queue
                        .current_index()
                        .map(|index| {
                            inner
                                .queue
                                .entries()
                                .iter()
                                .skip(index + 1)
                                .take(100)
                                .map(|e| e.location.clone())
                                .collect()
                        })
                        .unwrap_or_default(),
                },
            )
        };
        if let Some(choice) = &origin.choice {
            let _ = app.emit("cast-progress", "server");
            let remote = app.state::<crate::remote::RemoteService>();
            let db = &app.state::<AppState>().db;
            let session_id = match origin.handoff(&app, choice, &movie, &media, address).await {
                Ok(id) => id,
                Err(error) => {
                    self.end_cast(&app, &token, true);
                    return Err(error);
                }
            };
            let ready = tokio::select! {
                _ = cancelled.changed() => Err(invalid("Casting cancelled")),
                status = tokio::time::timeout(Duration::from_secs(if movie.receiver.enabled() { 98 } else { 52 }), async {
                    loop {
                        let sessions = remote.tv_remote(db, choice.id, None, None).await?;
                        let view = sessions.as_array().and_then(|list| list.iter().find(|v| v["id"] == session_id));
                        match view.and_then(|v| v["phase"].as_str()) {
                            Some("playing") => return Ok(()),
                            Some("starting") => tokio::time::sleep(Duration::from_millis(300)).await,
                            _ if view.is_some_and(|v| v["encoder"]["busy"] == true) => return Err(invalid("Encoder busy")),
                            _ if view.is_some_and(|v| v["encoder"]["failed"] == true) => return Err(invalid("Video conversion failed")),
                            Some("needs_phone") => return Err(invalid("Select a fresh RD+ source on this device.")),
                            _ => return Err(invalid("The server could not start playback. Choose This device to cast directly.")),
                        }
                    }
                }) => status.unwrap_or_else(|_| Err(invalid("The server did not confirm TV playback."))),
            };
            if ready.is_ok() && self.release_to_server(&token) {
                let _ = app.emit("cast-remote", (choice.id, &session_id));
                if choice.kind == "library" {
                    // Only retire the old preview after the receiver has
                    // confirmed playback. Never close a newer session.
                    let choice = choice.clone();
                    let preview = origin.stream.url().to_owned();
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let db = &app.state::<AppState>().db;
                        app.state::<crate::remote::RemoteService>()
                            .end_handed_off_preview(db, &choice, &preview)
                            .await;
                    });
                }
                return Ok(());
            }
            let _ = remote
                .tv_remote(
                    db,
                    choice.id,
                    Some(&session_id),
                    Some(&serde_json::json!({"action":"stop"})),
                )
                .await;
            self.end_cast(&app, &token, true);
            return ready.and(Err(invalid("The movie changed")));
        }
        // The first seek can outlive the display timeout. Start the
        // Android relay lease without dismissing the cancellable dialog.
        #[cfg(target_os = "android")]
        if let Some(snapshot) = self.snapshot() {
            crate::android::show_playing(&app, &snapshot);
        }
        let session = tokio::select! {
            result = start_delivery(&app,&origin,&movie,&media,address,true) => result.map_err(|e|e.message),
            _ = cancelled.changed() => Err(invalid("Casting cancelled")),
        };
        let (session, mut grant) = match session {
            Ok(session) => session,
            Err(error) => {
                self.end_cast(&app, &token, true);
                return Err(error);
            }
        };
        publish_route(&app, address, &session, media.quality);
        self.cast_status(&app, &token, session.status, grant.as_ref());
        tauri::async_runtime::spawn(async move {
            let service = app.state::<PlaybackService>();
            let mut session = session;
            let error = loop {
                let retry_format =
                    media.quality == kinora_cast::Quality::Auto && session.can_retry_format();
                let offloaded = grant.is_some() && origin.stream.cast_kind() == Some("torrent");
                if offloaded {
                    app.state::<kinora_torrent::TorrentService>()
                        .set_cast_offloaded(&movie.source, true)
                        .await;
                }
                let outcome = session
                    .run_until(
                        &mut rx,
                        async {
                            let _ = cancelled.changed().await;
                        },
                        |s| {
                            if let Some((route, effective)) = s.route_change {
                                let actual = if route == "direct" {
                                    media.quality
                                } else {
                                    effective
                                };
                                let _ = app.emit("cast-route", (address, route, actual));
                            }
                            service.cast_status(&app, &token, s, grant.as_ref());
                        },
                    )
                    .await;
                if offloaded {
                    app.state::<kinora_torrent::TorrentService>()
                        .set_cast_offloaded(&movie.source, false)
                        .await;
                }
                let mut selection =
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
                                quality: media.quality,
                                stream_server: origin.choice.clone(),
                            });
                            cast.snapshot.position =
                                cast.snapshot.duration.unwrap_or(cast.snapshot.position);
                            // Let mpv end the local session exactly once, including its history write.
                            if inner.player.as_ref().is_some_and(|p| p.stop().is_ok()) {
                                return;
                            }
                            break None;
                        }
                        Ok(SessionEnd::Quality(value)) => Some(Switch::Quality(value)),
                        Ok(SessionEnd::Subtitle(id)) => Some(Switch::Text(id)),
                        Ok(SessionEnd::Audio(id)) => Some(Switch::Audio(id)),
                        Err(e) if grant.is_some() && e.is::<kinora_cast::LoadRejected>() => {
                            // Fall back once at the last confirmed TV position.
                            grant.take();
                            None
                        }
                        Err(e) if retry_format && e.is::<kinora_cast::LoadRejected>() => {
                            media.quality = kinora_cast::Quality::Mobile;
                            None
                        }
                        // The protocol already attempted to rejoin the existing
                        // session. Losing the remote does not prove video stopped.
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
                let restore = selection.map(|_| (movie.clone(), media.clone()));
                let mut next = snapshot.clone();
                if let Some(Switch::Quality(value)) = selection {
                    media.quality = value;
                }
                if let Some(Switch::Audio(id)) = selection
                    && let Err(e) = switch_audio(&mut next, &mut media, id)
                {
                    break Some(e.to_string());
                }
                if let Some(Switch::Text(id)) = selection {
                    next.subtitle_track = id;
                    match selected_subtitles(&next, &movie.source) {
                        Ok(sub) => movie.subtitles = sub,
                        Err(e) => break Some(e.to_string()),
                    }
                }
                if selection.is_none() {
                    let _ = app.emit("cast-retrying", ());
                } else {
                    movie.receiver.tracks = track_menu(&next);
                }
                publish(&app, &service.inner, snapshot);
                let try_server = grant.take().is_some() && selection.is_some();
                let restart = tokio::select! {
                    result = start_delivery(&app, &origin, &movie, &media, address, try_server) => result,
                    _ = cancelled.changed() => break None,
                };
                (session, grant) = match restart {
                    Ok(s) => s,
                    Err(e) if e.rejected && restore.is_some() => {
                        // Only a rejected format warrants another LOAD. Do
                        // not take over someone else's TV after a disconnect.
                        (movie, media) = restore.unwrap();
                        let event = if matches!(selection, Some(Switch::Quality(_))) {
                            "cast-quality-rejected"
                        } else {
                            "cast-track-rejected"
                        };
                        selection = None;
                        let _ = app.emit(event, ());
                        tokio::select! {
                            result = start_delivery(&app, &origin, &movie, &media, address, try_server) => match result {
                                Ok(s) => s,
                                Err(e) => break Some(e.message.to_string()),
                            },
                            _ = cancelled.changed() => break None,
                        }
                    }
                    Err(e) => break Some(e.message.to_string()),
                };
                if let Some(change) = selection {
                    let mut inner = service.lock();
                    let Some(cast) = inner
                        .cast
                        .as_mut()
                        .filter(|c| token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx)))
                    else {
                        return;
                    };
                    cast.snapshot.audio_track = next.audio_track;
                    cast.snapshot.subtitle_track = next.subtitle_track;
                    if let Some(p) = &inner.player {
                        let _ = match change {
                            Switch::Quality(_) => Ok(()),
                            Switch::Audio(id) => p.set_audio_track(Some(id)),
                            Switch::Text(id) => p.set_subtitle_track(id),
                        };
                    }
                }
                publish_route(&app, address, &session, media.quality);
                service.cast_status(&app, &token, session.status, grant.as_ref());
            };
            if service.end_cast(&app, &token, false)
                && let Some(message) = error
            {
                let _ = app.emit("cast-failed", message);
            }
        });
        Ok(())
    }

    fn release_to_server(&self, token: &mpsc::WeakSender<Control>) -> bool {
        let mut inner = self.lock();
        if !inner
            .cast
            .as_ref()
            .is_some_and(|c| token.upgrade().is_some_and(|tx| tx.same_channel(&c.tx)))
        {
            return false;
        }
        // Keep the new owner alive when the phone closes. mpv's Stop event
        // closes local history without reporting a stale server position.
        if !inner.player.as_ref().is_some_and(|p| p.stop().is_ok()) {
            return false;
        }
        if let Some(session) = &mut inner.session {
            session.handed_off = true;
        }
        inner.cast.take();
        true
    }

    fn cast_status(
        &self,
        app: &AppHandle,
        token: &mpsc::WeakSender<Control>,
        status: Status,
        grant: Option<&crate::remote::CastGrant>,
    ) {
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
            s.cast_server = grant.map(|g| g.name.clone());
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
            let _ = app.emit("cast-retrying", status.reconnecting);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_preview_does_not_limit_the_tv_or_its_queue() {
        for height in [0, 480, 720, 1080] {
            assert_eq!(handoff_height("library", height), None);
        }
        assert_eq!(handoff_height("rd", 720), Some(720));
        assert_eq!(handoff_height("torrent", 1080), Some(1080));
        assert_eq!(handoff_height("rd", 0), None);
    }

    #[test]
    fn only_the_library_server_can_replace_a_transcoded_phone_stream() {
        // The multiplexed HLS index is unrelated to the original audio.
        assert_eq!(
            cast_audio_index(true, Some("library"), Some(1)).unwrap(),
            None
        );
        for other in [None, Some("rd"), Some("torrent")] {
            assert!(cast_audio_index(true, other, Some(1)).is_err());
        }
        assert_eq!(
            cast_audio_index(false, Some("library"), Some(3)).unwrap(),
            Some(3)
        );
        assert_eq!(cast_audio_index(false, None, Some(2)).unwrap(), Some(2));
    }
}
