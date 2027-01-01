//! Connects the playback engine to the database and the UI.
//!
//! The engine only plays locations. This service adds what a media center
//! needs around it: resume points, watch history, watched state, and
//! forwarding player state to the frontend as Tauri events.

mod cast;
mod layout;
pub(crate) mod sample;
mod screen;
use layout::Layout;
pub(crate) mod subtitles;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::watch;

use kinora_core::AppSettings;
#[cfg(not(target_os = "android"))]
use kinora_core::settings::VideoSurfaceMode;
use kinora_db::{Database, PositionUpdate, StreamReplay};
use kinora_playback::{
    EndReason, LoadOptions, PlaybackSnapshot, Player, PlayerConfig, PlayerEvent, Queue, QueueEntry,
    RepeatMode, SubtitleChoice, VideoSurface,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{AppState, CommandError, CommandResult};

/// Event names the frontend listens to.
pub const STATE_EVENT: &str = "player://state";
pub const ENDED_EVENT: &str = "player://ended";
pub const ERROR_EVENT: &str = "player://error";
pub const QUEUE_EVENT: &str = "player://queue";

/// How often the resume point is written while playing.
const SAVE_INTERVAL: Duration = Duration::from_secs(10);

enum OpenMode {
    Normal,
    Paused,
    Seek(f64),
    Stream(StreamSource, bool),
}

/// Keep the private loopback server alive for the lifetime of the source,
/// including seeks, repeats and handoff to Cast.
#[derive(Clone)]
pub enum StreamSource {
    Direct(String, Option<StreamReplay>),
    Debrid(Arc<kinora_network::debrid::DebridStream>, StreamReplay),
}

impl StreamSource {
    fn replay(&self) -> Option<&StreamReplay> {
        match self {
            Self::Direct(_, replay) => replay.as_ref(),
            Self::Debrid(_, replay) => Some(replay),
        }
    }

    fn same_file(&self, previous: Option<&StreamReplay>) -> bool {
        // A selected local cut keeps the last stream descriptor for a
        // later online replay. That does not make its mpv track IDs equal.
        !std::path::Path::new(self.url()).is_absolute()
            && previous.is_some()
            && self.replay() == previous
    }

    pub fn url(&self) -> &str {
        match self {
            Self::Direct(url, _) => url,
            Self::Debrid(stream, _) => stream.url(),
        }
    }
}

/// What is being played, for history and resume points.
#[derive(Debug)]
struct Session {
    layout: Layout,
    /// Invalidate outstanding subtitle work even on reopening the same URL.
    identity: Arc<()>,
    handed_off: bool,
    replay: Option<StreamReplay>,
    location: String,
    history_id: tokio::sync::oneshot::Receiver<i64>,
    last_saved: Instant,
    paused_at: Option<f64>,
    audio_delay: Option<f64>,
    // mpv clears track-list before the end event. Keep the last usable choice.
    subtitle: Option<SubtitleState>,
}

impl Session {
    fn checkpoint_due(&mut self, snapshot: &PlaybackSnapshot) -> bool {
        let stream = self.location.starts_with("kinora-stream://");
        if stream
            && !snapshot.idle
            && !snapshot.chapters.is_empty()
            && self.layout.chapters.is_empty()
        {
            self.layout.chapters = snapshot
                .chapters
                .iter()
                .take(1024)
                .map(|c| c.time)
                .collect();
        }
        let mut changed = false;
        // Don't interpret disappearing tracks during shutdown as an explicit Off.
        if stream
            && !snapshot.idle
            && self.subtitle.as_ref().is_none_or(|old| {
                old.id != snapshot.subtitle_track || old.delay != snapshot.subtitle_delay
            })
            && let Some(current) = SubtitleState::capture(snapshot)
        {
            changed = self.subtitle.is_some() || snapshot.paused;
            self.subtitle = Some(current);
        }
        if stream && !snapshot.idle && !snapshot.tracks.is_empty() {
            changed |= self
                .audio_delay
                .replace(snapshot.audio_delay)
                .is_some_and(|old| old != snapshot.audio_delay);
        }
        let due = changed
            || if snapshot.paused {
                // A seek while paused (including on Cast) is also a checkpoint.
                (stream
                    || self.location.contains("/api/items/") && self.location.ends_with("/stream"))
                    && self
                        .paused_at
                        .is_none_or(|p| (p - snapshot.position).abs() >= 1.0)
            } else {
                self.last_saved.elapsed() >= SAVE_INTERVAL
            };
        if !snapshot.paused || due {
            self.paused_at = snapshot.paused.then_some(snapshot.position);
        }
        if due {
            self.last_saved = Instant::now();
        }
        due
    }
}

#[derive(Debug, Clone, PartialEq)]
struct SubtitleState {
    id: Option<i64>,
    choice: Option<SubtitleChoice>,
    delay: f64,
}

impl SubtitleState {
    fn capture(s: &PlaybackSnapshot) -> Option<Self> {
        // A selected ID may arrive before its track list. An empty list
        // while switching sources is not the user's decision to turn off subs.
        let choice = match s.subtitle_track {
            Some(_) => Some(SubtitleChoice::current(s)?),
            None if s
                .tracks
                .iter()
                .any(|t| t.kind == kinora_playback::TrackKind::Subtitle) =>
            {
                None
            }
            None => return None,
        };
        Some(Self {
            id: s.subtitle_track,
            choice,
            delay: s.subtitle_delay,
        })
    }

    fn saved(id: i64, choice: Option<&str>, delay_ms: i64) -> Self {
        Self {
            id: (id >= 0).then_some(id),
            choice: choice.and_then(|json| serde_json::from_str(json).ok()),
            delay: delay_ms as f64 / 1000.0,
        }
    }

    fn restore(&self, options: &mut LoadOptions, same_file: bool) {
        options.subtitle_delay = self.delay;
        options.subtitle_choice = self.choice.clone();
        options.subtitle_track = match self.id {
            None => Some(None),
            Some(id) if same_file => Some(Some(id)),
            _ => None,
        };
    }
}

// Enqueue at event time, before spawning the async database task. A stop
// removes the session immediately, but a quick reopen of that episode must
// still be able to wait for its final local write. Other episodes never wait.
#[derive(Default)]
struct Checkpoints(std::collections::HashMap<String, watch::Receiver<()>>);

struct WriteTurn {
    previous: Option<watch::Receiver<()>>,
    done: watch::Sender<()>,
}

impl Checkpoints {
    fn enqueue(&mut self, location: &str) -> WriteTurn {
        self.0.retain(|_, rx| rx.has_changed().is_ok());
        let (done, rx) = watch::channel(());
        WriteTurn {
            previous: self.0.insert(location.to_owned(), rx),
            done,
        }
    }

    fn pending(&self, location: &str) -> Option<watch::Receiver<()>> {
        self.0.get(location).cloned()
    }
}

async fn wait_for_checkpoint(pending: Option<watch::Receiver<()>>) {
    if let Some(mut pending) = pending {
        // Dropping the sender also releases waiters if the write failed.
        let _ = pending.changed().await;
    }
}

impl WriteTurn {
    async fn ready(self) -> watch::Sender<()> {
        wait_for_checkpoint(self.previous).await;
        self.done
    }
}

#[derive(Default)]
struct Inner {
    screen: Option<screen::Stage>,
    discarded_preview: Option<String>,
    checkpoints: Checkpoints,
    player: Option<Player>,
    session: Option<Session>,
    queue: Queue,
    cast: Option<cast::Casting>,
    /// Resolved source, kept private (can include a proxy token).
    source: Option<(String, StreamSource)>,
    /// The playing file is a server's HLS stream that starts this far
    /// into the film: only the part it has encoded can be seeked in.
    transcoded: Option<Transcoded>,
    /// The playing file is being reopened at another point; its end and
    /// the reload are one play, not two.
    restarting: Option<Restart>,
}

#[derive(Debug, Clone)]
struct Restart {
    location: String,
    /// The new stream has been handed to the player: an error from now on
    /// is the new stream's, not the old one's.
    loaded: bool,
}

#[derive(Debug, Clone)]
struct Transcoded {
    location: String,
    start: f64,
}

/// Seconds short of the encoded part's end beyond which a seek restarts
/// the stream instead: the last segment may still be being written.
const ENCODED_MARGIN: f64 = 4.0;

/// The queue as the frontend sees it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    pub entries: Vec<QueueEntry>,
    pub current: Option<usize>,
    pub repeat: RepeatMode,
    pub stop_after_current: bool,
    pub has_next: bool,
    pub has_previous: bool,
}

impl From<&Queue> for QueueView {
    fn from(q: &Queue) -> Self {
        Self {
            entries: q.entries().to_vec(),
            current: q.current_index(),
            repeat: q.repeat(),
            stop_after_current: q.stops_after_current(),
            has_next: q.has_next(),
            has_previous: q.has_previous(),
        }
    }
}

/// Which way to move in the queue.
#[derive(Debug, Clone, Copy)]
pub enum Step {
    Next,
    Previous,
    To(usize),
}

/// Result of opening a location.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenResult {
    pub location: String,
    /// Where playback starts, in seconds (non-zero when resuming).
    pub start: f64,
}

pub struct PlaybackService {
    inner: Arc<Mutex<Inner>>,
}

impl PlaybackService {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Run `f` with the live player, if there is one.
    pub fn with_player<T>(
        &self,
        f: impl FnOnce(&Player) -> kinora_playback::PlaybackResult<T>,
    ) -> CommandResult<T> {
        let inner = self.lock();
        let player = inner
            .player
            .as_ref()
            .filter(|p| p.is_alive())
            .ok_or_else(|| CommandError::Playback("nothing is playing".into()))?;
        f(player).map_err(|e| CommandError::Playback(e.to_string()))
    }

    /// The location the current playback is recorded under (its resume
    /// point and history), if something is playing.
    pub fn session_location(&self) -> Option<String> {
        self.lock().session.as_ref().map(|s| s.location.clone())
    }

    pub fn active_stream_url(&self, location: &str) -> Option<String> {
        let inner = self.lock();
        inner
            .source
            .as_ref()
            .filter(|(key, _)| key == location)
            .map(|(_, source)| source.url().to_owned())
    }

    pub fn snapshot(&self) -> Option<PlaybackSnapshot> {
        let inner = self.lock();
        inner
            .cast
            .as_ref()
            .map(|c| c.snapshot.clone())
            .or_else(|| inner.player.as_ref().map(Player::snapshot))
    }

    /// Settings are also accessible above a running video. Only touch the
    /// relevant filters so changing a colour cannot interrupt audio.
    pub fn apply_presentation(
        &self,
        before: &AppSettings,
        after: &AppSettings,
    ) -> CommandResult<()> {
        let audio = before.playback.audio_mode != after.playback.audio_mode;
        #[cfg(target_os = "android")]
        if audio {
            crate::android::audio_mode(after.playback.audio_mode)?;
        }
        let style = kinora_playback::SubtitleStyle::from(&after.subtitles);
        let restyle = style != kinora_playback::SubtitleStyle::from(&before.subtitles);
        let inner = self.lock();
        if let Some(player) = inner
            .player
            .as_ref()
            .filter(|p| p.is_alive() && !p.snapshot().idle)
        {
            if restyle {
                player
                    .set_subtitle_style(&style)
                    .map_err(|e| CommandError::Playback(e.to_string()))?;
            }
            #[cfg(not(target_os = "android"))]
            if audio {
                player
                    .set_audio_mode(after.playback.audio_mode)
                    .map_err(|e| CommandError::Playback(e.to_string()))?;
            }
        }
        Ok(())
    }

    /// Drop an idle player so the next file picks up new settings.
    pub fn settings_changed(&self) {
        let old = {
            let mut inner = self.lock();
            if inner.player.as_ref().is_some_and(|p| p.snapshot().idle) {
                inner.player.take()
            } else {
                None
            }
        };
        // Dropped outside the lock: dropping joins the event thread, which may
        // be waiting for that lock.
        drop(old);
    }

    /// The queue right now.
    pub fn queue(&self) -> QueueView {
        QueueView::from(&self.lock().queue)
    }

    /// Change the queue without changing what plays, and tell the frontend.
    pub fn edit_queue<T>(&self, app: &AppHandle, f: impl FnOnce(&mut Queue) -> T) -> T {
        let (result, view) = {
            let mut inner = self.lock();
            let result = f(&mut inner.queue);
            (result, QueueView::from(&inner.queue))
        };
        let _ = app.emit(QUEUE_EVENT, &view);
        result
    }

    pub async fn play_stream(
        &self,
        app: &AppHandle,
        entry: QueueEntry,
        source: StreamSource,
        start_paused: bool,
    ) -> CommandResult<OpenResult> {
        let title = entry.given_title();
        let location = entry.location.clone();
        self.edit_queue(app, |q| {
            q.replace(vec![entry], 0);
        });
        self.open_inner(
            app,
            location,
            title,
            true,
            true,
            OpenMode::Stream(source, start_paused),
        )
        .await
    }

    /// Replace the queue and play from `start`.
    pub async fn play_queue(
        &self,
        app: &AppHandle,
        entries: Vec<QueueEntry>,
        start: usize,
        resume: bool,
    ) -> CommandResult<OpenResult> {
        self.play_queue_with_pause(app, entries, start, resume, false)
            .await
    }

    pub async fn play_queue_with_pause(
        &self,
        app: &AppHandle,
        entries: Vec<QueueEntry>,
        start: usize,
        resume: bool,
        paused: bool,
    ) -> CommandResult<OpenResult> {
        let entry = self
            .edit_queue(app, |q| q.replace(entries, start).cloned())
            .ok_or_else(|| CommandError::Invalid("nothing to play".into()))?;
        let title = entry.given_title();
        let mode = if paused {
            OpenMode::Paused
        } else {
            OpenMode::Normal
        };
        self.open_inner(app, entry.location, title, resume, true, mode)
            .await
    }

    /// Play the next or previous entry, or a given one.
    pub async fn step(&self, app: &AppHandle, step: Step) -> CommandResult<Option<OpenResult>> {
        let entry = self.edit_queue(app, |q| {
            match step {
                Step::Next => q.skip_forward(),
                Step::Previous => q.skip_back(),
                Step::To(i) => q.jump(i),
            }
            .cloned()
        });
        match entry {
            Some(e) => {
                let title = e.given_title();
                Ok(Some(
                    self.open_inner(app, e.location, title, true, true, OpenMode::Normal)
                        .await?,
                ))
            }
            None => Ok(None),
        }
    }

    /// Open `location`, resuming from the stored position when `resume`.
    /// Opening something that is not in the queue replaces the queue.
    pub async fn open(
        &self,
        app: &AppHandle,
        location: String,
        resume: bool,
    ) -> CommandResult<OpenResult> {
        self.open_inner(app, location, None, resume, false, OpenMode::Normal)
            .await
    }

    /// Seek to `target` seconds. A server's transcoded stream holds only
    /// the part it has encoded so far, from where it started; a seek
    /// outside that part starts a new stream at the target.
    pub async fn seek(&self, app: &AppHandle, target: f64) -> CommandResult<()> {
        let restart = {
            let inner = self.lock();
            let player = inner
                .player
                .as_ref()
                .filter(|p| p.is_alive())
                .ok_or_else(|| CommandError::Playback("nothing is playing".into()))?;
            let snapshot = player.snapshot();
            // A stream started at the very end would hold nothing.
            let target = match snapshot.duration {
                Some(d) if d > 2.0 => target.clamp(0.0, d - 2.0),
                _ => target.max(0.0),
            };
            match (&inner.transcoded, snapshot.location) {
                (Some(t), Some(location)) if t.location == location => {
                    let end = t.start + player.stream_length().unwrap_or(0.0);
                    let inside = target >= t.start - 0.5 && target <= end - ENCODED_MARGIN;
                    (!inside).then_some((location, snapshot.media_title, target))
                }
                _ => None,
            }
        };
        match restart {
            Some((location, title, target)) => {
                tracing::info!(
                    target,
                    "seek outside the encoded part; restarting the stream"
                );
                self.lock().restarting = Some(Restart {
                    location: location.clone(),
                    loaded: false,
                });
                let result = self
                    .open_inner(app, location, title, false, true, OpenMode::Seek(target))
                    .await;
                if result.is_err() {
                    self.lock().restarting = None;
                }
                result.map(|_| ())
            }
            None => self.with_player(|p| p.seek_to(target)),
        }
    }

    /// Open `location`. `OpenMode::Seek` overrides the resume point and keeps the
    /// current file's track choices (a stream restarted at a seek target).
    async fn open_inner(
        &self,
        app: &AppHandle,
        location: String,
        title: Option<String>,
        resume: bool,
        from_queue: bool,
        mode: OpenMode,
    ) -> CommandResult<OpenResult> {
        let state = app.state::<AppState>();
        let settings = state.settings.read().await.clone();
        #[cfg(target_os = "android")]
        let (location, title, document) = crate::android::open_document(location, title)?;
        let location = canonical_location(&location)?;
        let (location, stream_url) = app
            .state::<crate::network::NetworkService>()
            .resolve(&state.db, &location)
            .await?;
        #[cfg(target_os = "android")]
        let stream_url = stream_url.or(document);

        let catalog_stream = location.starts_with("kinora-stream://");
        let pending = self.lock().checkpoints.pending(&location);
        let (saved, subtitles) = tokio::try_join!(
            async {
                wait_for_checkpoint(pending).await;
                state.db.resume_with_layout(&location).await
            },
            state.db.downloaded_subtitles(&location),
        )?;
        let mut options = LoadOptions::default();
        if let Some((p, previous, choice, layout)) = saved.as_ref().filter(|_| resume) {
            let position = p.position_ms as f64 / 1000.0;
            let percent = p
                .duration_ms
                .filter(|d| *d > 0)
                .map(|d| p.position_ms as f64 * 100.0 / d as f64);
            let pb = &settings.playback;
            let resumable = percent.is_none_or(|pc| {
                pc >= pb.resume_threshold_percent && pc < pb.watched_threshold_percent
            });
            if (catalog_stream || resumable) && position > 0.0 {
                options.start = Some(position);
                if catalog_stream && let OpenMode::Stream(source, _) = &mode {
                    if let Some(layout) = Layout::previous(layout.as_deref(), previous.as_ref()) {
                        layout.compare(source, &mut options);
                    }
                    options.resume_duration =
                        p.duration_ms.filter(|d| *d > 0).map(|d| d as f64 / 1000.);
                }
            }
            // Track IDs are local to the selected encode.
            if !catalog_stream {
                options.audio_track = p.audio_track.map(Some);
                options.subtitle_track =
                    p.subtitle_track.map(|t| if t < 0 { None } else { Some(t) });
            } else if let Some(id) = p.subtitle_track {
                let same_file = matches!(&mode, OpenMode::Stream(source, _) if source.same_file(previous.as_ref()));
                SubtitleState::saved(id, choice.as_deref(), p.subtitle_delay_ms)
                    .restore(&mut options, same_file);
            }
            options.subtitle_delay = p.subtitle_delay_ms as f64 / 1000.0;
            options.audio_delay = p.audio_delay_ms as f64 / 1000.0;
        }
        if catalog_stream
            && options.subtitle_choice.is_none()
            && options.subtitle_track.is_none()
            && let Some(preference) = state.db.profile_subtitle(&location).await?
        {
            match preference {
                Some(track) => {
                    options.subtitle_choice = Some(SubtitleChoice::from_profile(
                        &track.language,
                        track.forced,
                        track.sdh,
                    ))
                }
                None => options.subtitle_track = Some(None),
            }
        }
        // A stalled stream can be replaced while still open. Its live
        // position is more precise than the last ten-second checkpoint.
        if let OpenMode::Stream(source, _) = &mode
            && let Some(s) = self.snapshot()
            && s.location.as_ref() == Some(&location)
            && s.position > 0.0
            && !s.checking_resume
            && s.resume_review.is_none()
        {
            options.start = Some(s.position);
            options.resume_duration = s.duration.filter(|d| *d > 0.).or(options.resume_duration);
            if let Some(session) = self
                .lock()
                .session
                .as_ref()
                .filter(|session| session.location == location)
            {
                session.layout.compare(source, &mut options);
            }
            options.audio_delay = s.audio_delay;
            options.subtitle_delay = s.subtitle_delay;
            if let Some(subtitle) = SubtitleState::capture(&s) {
                let same_file = self.lock().session.as_ref().is_some_and(|session| {
                    session.location == location && source.same_file(session.replay.as_ref())
                });
                subtitle.restore(&mut options, same_file);
            }
        }
        if matches!(mode, OpenMode::Paused) {
            options.paused = true;
        }
        if let OpenMode::Seek(at) = mode {
            options.start = Some(at);
            if let Some(s) = self.snapshot() {
                options.paused = s.paused;
                options.audio_track = Some(s.audio_track);
                options.subtitle_track = Some(s.subtitle_track);
                options.subtitle_delay = s.subtitle_delay;
                options.audio_delay = s.audio_delay;
            }
        }
        // Subtitles a plugin downloaded for it before, if still there.
        options.external_subtitles = subtitles
            .into_iter()
            .filter(|p| std::path::Path::new(p).is_file())
            .collect();
        let stage_id = {
            let inner = self.lock();
            if let Some(stage) = &inner.screen {
                if stage.location != location
                    || stage.start.is_none()
                    || !options.paused && !matches!(mode, OpenMode::Stream(_, true))
                {
                    return Err(CommandError::Playback("screen transfer pending".into()));
                }
                if !matches!(mode, OpenMode::Seek(_)) {
                    options.start = stage.start;
                    options.resume_duration = None;
                }
                Some(stage.id.clone())
            } else {
                None
            }
        };
        let stream = match mode {
            OpenMode::Stream(source, paused) => {
                // A cast handoff needs mpv's tracks without briefly playing
                // the next episode through the phone speaker.
                options.paused = paused;
                Some(source)
            }
            // Repeat within the current session can reuse the resolved URL.
            _ if catalog_stream => Some(
                self.lock()
                    .source
                    .as_ref()
                    .filter(|(key, _)| key == &location)
                    .map(|(_, url)| url.clone())
                    .ok_or_else(|| CommandError::Playback("choose a stream source".into()))?,
            ),
            _ => None,
        };
        options.stream_url = stream.as_ref().map(|s| s.url().to_owned()).or(stream_url);
        let given_title = title.clone();
        options.title = title;
        let start = options.start.unwrap_or(0.0);
        let mut transcoded = None;
        if let Some(source) = app
            .state::<crate::remote::RemoteService>()
            .player_source(&state.db, &location, start)
            .await?
        {
            options.stream_url = Some(source.url);
            if source.transcoded {
                // The server starts the stream at the resume point, and
                // its timestamps say where in the film that is.
                options.start = None;
                options.absolute_time = true;
                options.duration = source.duration;
                transcoded = Some(Transcoded {
                    location: location.clone(),
                    start,
                });
            }
        }

        let (dead, replaced) = {
            let mut inner = self.lock();
            if inner.screen.as_ref().map(|s| &s.id) != stage_id.as_ref() {
                return Err(CommandError::Playback("screen transfer changed".into()));
            }
            let dead = inner.player.take_if(|p| !p.is_alive());
            if inner.player.is_none() {
                inner.player =
                    Some(self.create_player(app, &settings, &state.paths.screenshots())?);
            }
            let player = inner.player.as_ref().expect("player was just created");
            let source = stream.unwrap_or_else(|| {
                StreamSource::Direct(
                    options
                        .stream_url
                        .clone()
                        .unwrap_or_else(|| location.clone()),
                    None,
                )
            });
            player
                .load(&location, options)
                .map_err(|e| CommandError::Playback(e.to_string()))?;
            inner.discarded_preview = None;
            if let Some(stage) = &mut inner.screen {
                stage.opened = true;
                stage.frame = false;
            }
            let replaced = inner.source.as_ref().and_then(|(key, old)| {
                let url = old.url();
                (key.starts_with("kinora-stream://")
                    && url.starts_with("http://127.0.0.1:")
                    && url != source.url())
                .then(|| url.to_owned())
            });
            inner.source = Some((location.clone(), source));
            inner.transcoded = transcoded;
            if let Some(r) = inner.restarting.as_mut()
                && r.location == location
            {
                r.loaded = true;
            }
            if from_queue {
                // Same file, canonical spelling, so later lookups match.
                if let Some(i) = inner.queue.current_index() {
                    inner.queue.set_location(i, &location);
                }
            } else {
                inner.queue.sync_to(&location, given_title.as_deref());
            }
            let _ = app.emit(QUEUE_EVENT, QueueView::from(&inner.queue));
            (dead, replaced)
        };
        drop(dead);
        if let Some(url) = replaced {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                app.state::<kinora_torrent::TorrentService>()
                    .retire(&url)
                    .await;
            });
        }
        tracing::info!(catalog_stream, start, "opening media");
        Ok(OpenResult { location, start })
    }

    fn create_player(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
        shots: &std::path::Path,
    ) -> CommandResult<Player> {
        ensure_c_numeric_locale();
        #[cfg(target_os = "android")]
        let surface = VideoSurface::Attached;
        #[cfg(not(target_os = "android"))]
        let surface = match settings.playback.video_surface {
            VideoSurfaceMode::Window => VideoSurface::OwnWindow,
            VideoSurfaceMode::Embedded => embedded_surface(app).unwrap_or_else(|| {
                tracing::warn!(
                    "embedded video is not available on this platform; using a player window"
                );
                VideoSurface::OwnWindow
            }),
        };
        let config = PlayerConfig::from_settings(settings, surface, shots.to_path_buf());
        #[cfg(target_os = "android")]
        let config = crate::android::output::configure(config, &settings.playback);
        let event_app = app.clone();
        let inner = Arc::clone(&self.inner);
        let player = Player::new(config, move |event| handle_event(&event_app, &inner, event))
            .map_err(|e| CommandError::Playback(e.to_string()))?;
        #[cfg(target_os = "android")]
        {
            crate::android::give_surface(&player);
            if crate::android::audio_mode(settings.playback.audio_mode).is_err() {
                tracing::warn!("Audio effects unavailable on the current output");
                let _ = app.emit("player://audio-effect-unavailable", ());
            }
        }
        #[cfg(target_os = "linux")]
        app.state::<crate::video_area::VideoArea>()
            .connect_player(&player);
        Ok(player)
    }
}

/// Paths are made absolute so the same file always has the same resume key;
/// URLs are kept as they are.
fn canonical_location(location: &str) -> CommandResult<String> {
    let location = location.trim();
    if location.is_empty() {
        return Err(CommandError::Invalid("nothing to open".into()));
    }
    if is_url(location) {
        return Ok(location.to_string());
    }
    let path = std::path::Path::new(location);
    let canonical = kinora_core::paths::canonical(path)
        .map_err(|e| CommandError::Invalid(format!("cannot open {location}: {e}")))?;
    if !canonical.is_file() {
        return Err(CommandError::Invalid(format!("{location} is not a file")));
    }
    Ok(canonical.display().to_string())
}

/// True for `scheme://...` locations (http, https, rtsp, smb, ...).
pub fn is_url(location: &str) -> bool {
    location.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn publish(app: &AppHandle, inner: &Arc<Mutex<Inner>>, snapshot: PlaybackSnapshot) {
    let _ = app.emit(STATE_EVENT, &snapshot);
    #[cfg(target_os = "android")]
    crate::android::show_playing(app, &snapshot);
    let checkpoint = {
        let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        let Inner {
            session,
            checkpoints,
            ..
        } = &mut *guard;
        match session.as_mut() {
            Some(s)
                if !s.handed_off
                    && snapshot.location.as_ref() == Some(&s.location)
                    && snapshot.position > 0.0 =>
            {
                s.checkpoint_due(&snapshot).then(|| {
                    (
                        s.replay.clone(),
                        s.subtitle.clone(),
                        s.layout.clone(),
                        checkpoints.enqueue(&s.location),
                    )
                })
            }
            _ => None,
        }
    };
    if let Some((replay, subtitle, layout, turn)) = checkpoint
        && let Some(location) = snapshot.location.clone()
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let done = turn.ready().await;
            save_position(
                &app,
                &location,
                &snapshot,
                replay.as_ref(),
                subtitle.as_ref(),
                &layout,
                done,
            )
            .await;
        });
    }
}

fn handle_event(app: &AppHandle, inner: &Arc<Mutex<Inner>>, event: PlayerEvent) {
    match event {
        PlayerEvent::State(snapshot) => {
            {
                let guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                if (snapshot.resume_review.is_some() || guard.screen.is_some())
                    && !snapshot.paused
                    && let Some(player) = &guard.player
                    && (player.snapshot().resume_review.is_some() || guard.screen.is_some())
                {
                    let _ = player.pause();
                }
                if guard.cast.is_some() {
                    // mpv can be unpaused directly in its own window.
                    if !snapshot.paused
                        && let Some(player) = &guard.player
                    {
                        let _ = player.pause();
                    }
                    return;
                }
            }
            publish(app, inner, snapshot);
        }
        PlayerEvent::FirstFrame { location } => {
            if let Some(stage) = &mut inner.lock().unwrap_or_else(|e| e.into_inner()).screen
                && stage.start.is_some()
                && stage.location == location
            {
                stage.frame = true;
            }
            let _ = app.emit("player://first-frame", ());
        }
        PlayerEvent::FileLoaded { location } => {
            {
                let guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                if guard.discarded_preview.as_ref() == Some(&location)
                    || guard
                        .screen
                        .as_ref()
                        .is_some_and(|stage| stage.start.is_some() && stage.location == location)
                {
                    return;
                }
            }
            let _ = app.emit("player://file-loaded", ());
            // Install the session before dispatching the DB write. A pause or
            // stop can arrive while the history row is still being inserted.
            let (tx, history_id) = tokio::sync::oneshot::channel();
            let title = {
                let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                let restarted = guard
                    .restarting
                    .take_if(|r| r.location == location)
                    .is_some()
                    && guard
                        .session
                        .as_ref()
                        .is_some_and(|s| s.location == location);
                let title = guard.player.as_ref().and_then(|p| p.snapshot().media_title);
                let replay = guard
                    .source
                    .as_ref()
                    .filter(|(key, _)| key == &location)
                    .and_then(|(_, source)| source.replay())
                    .cloned();
                if restarted {
                    return;
                }
                let layout = guard
                    .source
                    .as_ref()
                    .filter(|(key, _)| key == &location)
                    .map(|(_, source)| Layout::from_source(source))
                    .unwrap_or_default();
                guard.session = Some(Session {
                    layout,
                    identity: Arc::new(()),
                    handed_off: false,
                    replay,
                    location: location.clone(),
                    history_id,
                    last_saved: Instant::now(),
                    paused_at: None,
                    audio_delay: None,
                    subtitle: None,
                });
                title
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let db = app.state::<AppState>().db.clone();
                match db.start_history(&location, title.as_deref()).await {
                    Ok(id) => {
                        let _ = tx.send(id);
                    }
                    Err(e) => tracing::warn!(error = %e, "could not record history"),
                }
            });
        }
        PlayerEvent::Ended {
            location,
            reason,
            position,
            duration,
            error,
        } => {
            let (session, turn, snapshot, cast_target, item_id) = {
                let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(r) = guard.restarting.as_ref().filter(|r| r.location == location) {
                    if !(r.loaded && reason == EndReason::Error) {
                        // The old stream ended (replaced, or it reached the
                        // end of what was encoded while the new one was
                        // being started): nothing ended for the viewer, the
                        // queue stays put and the history entry carries on.
                        return;
                    }
                    // The new stream failed: this play ends here.
                    guard.restarting = None;
                }
                if guard
                    .transcoded
                    .as_ref()
                    .is_some_and(|t| t.location == location)
                {
                    guard.transcoded = None;
                }
                let mut cast = guard
                    .cast
                    .take_if(|c| c.snapshot.location.as_ref() == Some(&location));
                let cast_target = cast.as_mut().and_then(|c| c.finished.take());
                let snapshot = cast
                    .map(|c| c.snapshot)
                    .or_else(|| guard.player.as_ref().map(Player::snapshot));
                let session = guard.session.take_if(|s| s.location == location);
                let turn = guard.checkpoints.enqueue(&location);
                let item_id = guard
                    .queue
                    .entries()
                    .iter()
                    .find(|entry| {
                        entry.location == location && entry.kind.as_deref() == Some("episode")
                    })
                    .and_then(|entry| entry.item_id);
                (session, turn, snapshot, cast_target, item_id)
            };
            let reason = if cast_target.is_some() {
                EndReason::Eof
            } else {
                reason
            };
            let position = snapshot
                .as_ref()
                .filter(|s| s.cast_device.is_some())
                .map_or(position, |s| s.position);
            if let Some(message) = &error {
                let debrid_error = inner
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .source
                    .as_ref()
                    .and_then(|(key, source)| match source {
                        StreamSource::Debrid(stream, _) if key == &location => {
                            Some(stream.failure().unwrap_or("rd_player"))
                        }
                        _ => None,
                    });
                let message = debrid_error.unwrap_or(message);
                let _ = app.emit(
                    ERROR_EVENT,
                    serde_json::json!({ "location": location, "message": message }),
                );
            }
            let _ = app.emit(
                ENDED_EVENT,
                serde_json::json!({ "location": location, "reason": reason, "position": position, "cast":cast_target }),
            );
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                finish(
                    &app,
                    &location,
                    reason,
                    position,
                    duration,
                    (session, turn),
                    snapshot,
                )
                .await;
                if location.starts_with("kinora-stream://v1/") {
                    let _ = app.emit("player://stream-progress", &location);
                } else if item_id.is_some()
                    || (location.starts_with("http")
                        && location.contains("/api/items/")
                        && location.ends_with("/stream"))
                {
                    // This must follow finish_history and the server progress
                    // report. The earlier ended event can race those writes.
                    let _ = app.emit("player://library-progress",
                        serde_json::json!({ "itemId": item_id, "remote": item_id.is_none().then_some(&location) }));
                }
                // Only a file that played to its end moves the queue on; a
                // stop, an error or a replaced file does not.
                if reason == EndReason::Eof {
                    let service = app.state::<PlaybackService>();
                    let next = service.edit_queue(&app, |q| {
                        if q.current().is_some_and(|e| e.location == location) {
                            q.advance_after_end().cloned()
                        } else {
                            None
                        }
                    });
                    if let Some(entry) = next
                        && let Err(e) = service
                            .open_inner(
                                &app,
                                entry.location.clone(),
                                entry.given_title(),
                                true,
                                true,
                                OpenMode::Normal,
                            )
                            .await
                    {
                        tracing::warn!(error = %e, "could not play the next queue entry");
                        let _ = app.emit(
                            ERROR_EVENT,
                            serde_json::json!({ "location": entry.location, "message": e.to_string() }),
                        );
                    }
                }
            });
        }
        PlayerEvent::Shutdown => {
            inner.lock().unwrap_or_else(|e| e.into_inner()).cast = None;
            tracing::info!("player shut down; a new one is created on the next open");
        }
    }
}

async fn finish(
    app: &AppHandle,
    location: &str,
    reason: EndReason,
    position: f64,
    duration: Option<f64>,
    closing: (Option<Session>, WriteTurn),
    snapshot: Option<PlaybackSnapshot>,
) {
    let (session, turn) = closing;
    let done = turn.ready().await;
    let state = app.state::<AppState>();
    let watched_pct = state
        .settings
        .read()
        .await
        .playback
        .watched_threshold_percent;
    // A replacement that failed before FileLoaded has no progress of its own.
    if session.is_none()
        && (location.starts_with("kinora-stream://") || location.ends_with("/stream"))
    {
        return;
    }
    let stream_error = reason == EndReason::Error && location.starts_with("kinora-stream://");
    let handed_off = session.as_ref().is_some_and(|s| s.handed_off);
    let completed = !handed_off
        && (reason == EndReason::Eof
            || (!stream_error
                && duration.is_some_and(|d| d > 0.0 && position * 100.0 / d >= watched_pct)));
    let db: &Database = &state.db;
    let snapshot_title = snapshot.as_ref().and_then(|s| s.media_title.clone());
    let result = if completed {
        db.clear_position(location).await
    } else if position > 0.0 && (reason != EndReason::Error || (session.is_some() && stream_error))
    {
        let mut snap = snapshot.unwrap_or_default();
        snap.position = position;
        snap.duration = duration;
        save_position_with(
            db,
            location,
            &snap,
            session.as_ref().and_then(|s| s.replay.as_ref()),
            session.as_ref().and_then(|s| s.subtitle.as_ref()),
            session.as_ref().map(|s| &s.layout),
        )
        .await
    } else {
        Ok(())
    };
    if let Err(e) = result {
        tracing::warn!(error = %e, "could not update resume point");
    } else if stream_error && position > 0.0 && !handed_off {
        // A replacement may only load after the last scene is durable.
        let _ = app.emit(
            "player://failed-checkpoint",
            serde_json::json!({"location": location, "position": position}),
        );
    }
    drop(done);
    // A Kinora server's item: the server keeps its own resume point.
    if !handed_off && (completed || (reason != EndReason::Error && position > 0.0)) {
        app.state::<crate::remote::RemoteService>()
            .report(db, &state.paths, location, position, duration, completed)
            .await;
    }
    if let Some(session) = session
        && let Ok(id) = session.history_id.await
    {
        let ms = (position * 1000.0) as i64;
        let title = snapshot_title.as_deref();
        if let Err(e) = db
            .finish_history(
                id,
                ms,
                duration.map(|d| (d * 1000.0) as i64),
                completed,
                title,
            )
            .await
        {
            tracing::warn!(error = %e, "could not finish history entry");
        }
    }
    #[cfg(target_os = "android")]
    crate::commands::tv::update(app);
}

async fn save_position(
    app: &AppHandle,
    location: &str,
    snapshot: &PlaybackSnapshot,
    replay: Option<&StreamReplay>,
    subtitle: Option<&SubtitleState>,
    layout: &Layout,
    done: watch::Sender<()>,
) {
    let state = app.state::<AppState>();
    if let Err(e) = save_position_with(
        &state.db,
        location,
        snapshot,
        replay,
        subtitle,
        Some(layout),
    )
    .await
    {
        tracing::warn!(error = %e, "could not save resume point");
    } else if snapshot.paused && location.starts_with("kinora-stream://") {
        let _ = app.emit("player://paused-checkpoint", location);
    }
    drop(done);
    #[cfg(target_os = "android")]
    if snapshot.paused {
        crate::commands::tv::update(app);
    }
    let sent = app
        .state::<crate::remote::RemoteService>()
        .report(
            &state.db,
            &state.paths,
            location,
            snapshot.position,
            snapshot.duration,
            false,
        )
        .await;
    if sent && snapshot.paused && location.starts_with("http") {
        let _ = app.emit("player://paused-checkpoint", location);
    }
}

async fn save_position_with(
    db: &Database,
    location: &str,
    s: &PlaybackSnapshot,
    replay: Option<&StreamReplay>,
    subtitle: Option<&SubtitleState>,
    layout: Option<&Layout>,
) -> kinora_db::DbResult<()> {
    let choice = subtitle
        .and_then(|sub| sub.choice.as_ref())
        .map(serde_json::to_string)
        .transpose()?;
    let layout = layout
        .filter(|_| location.starts_with("kinora-stream://"))
        .map(serde_json::to_string)
        .transpose()?;
    db.save_checkpoint_with_layout(
        &PositionUpdate {
            location,
            file_id: None,
            position_ms: (s.position * 1000.0) as i64,
            duration_ms: s.duration.map(|d| (d * 1000.0) as i64),
            audio_track: s.audio_track,
            // -1 records "subtitles off" so it is restored as off.
            subtitle_track: Some(
                subtitle
                    .map_or(s.subtitle_track, |sub| sub.id)
                    .unwrap_or(-1),
            ),
            // mpv can expose a single-precision value, e.g. 0.699999988.
            // Truncating it loses a millisecond on every resume.
            subtitle_delay_ms: (subtitle.map_or(s.subtitle_delay, |sub| sub.delay) * 1000.0).round()
                as i64,
            audio_delay_ms: (s.audio_delay * 1000.0).round() as i64,
        },
        replay,
        choice.as_deref(),
        layout.as_deref(),
    )
    .await
}

#[cfg(not(target_os = "android"))]
/// The native window mpv should render into, when embedding works here:
/// the main window on Windows or a child window on X11.
/// Wayland draws into the main window using the render API.
fn embedded_surface(app: &AppHandle) -> Option<VideoSurface> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let window = app.get_webview_window("main")?;
    #[cfg(target_os = "linux")]
    {
        let area = app.state::<crate::video_area::VideoArea>();
        if area.is_wayland() {
            return Some(VideoSurface::Wayland);
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(parent) = x11_parent(&window) {
        let area = app.state::<crate::video_area::VideoArea>();
        return area
            .window_in(parent)
            .map(|id| VideoSurface::Embedded(i64::from(id)));
    }
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(VideoSurface::Embedded(h.hwnd.get() as i64)),
        _ => None,
    }
}

/// The X11 window id of `window`, when it is an X11 window.
pub fn x11_parent(window: &tauri::WebviewWindow) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if !cfg!(target_os = "linux") {
        return None;
    }
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

/// mpv requires the C numeric locale; GTK changes it to the user's locale at
/// start-up, which would make mpv refuse to initialise.
fn ensure_c_numeric_locale() {
    #[cfg(unix)]
    // SAFETY: called before mpv starts, from the thread creating the player.
    unsafe {
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rapid_reopen_waits_for_the_latest_local_write_only() {
        let mut writes = Checkpoints::default();
        let pause = writes.enqueue("episode").ready().await;
        let change = writes.enqueue("episode");
        let stop = writes.enqueue("episode");
        let resume = wait_for_checkpoint(writes.pending("episode"));
        let other = writes.enqueue("next").ready().await;
        tokio::pin!(resume);
        let next_write = change.ready();
        tokio::pin!(next_write);
        tokio::select! {
            biased;
            _ = &mut resume => panic!("read overtook stop"),
            _ = &mut next_write => panic!("change overtook pause"),
            _ = tokio::task::yield_now() => {}
        }
        drop(pause);
        let changed = next_write.await;
        drop(changed);
        let stopped = stop.ready().await;
        tokio::select! {
            biased;
            _ = &mut resume => panic!("read overtook stop"),
            _ = tokio::task::yield_now() => {}
        }
        drop(stopped);
        resume.await;
        drop(other);
    }

    #[tokio::test]
    async fn pause_then_switch_subtitle_and_resume_a_different_encode() {
        use kinora_playback::{Track, TrackKind};
        let track = |id, language: &str| Track {
            id,
            kind: TrackKind::Subtitle,
            title: None,
            language: Some(language.into()),
            codec: Some("subrip".into()),
            default: false,
            forced: false,
            hearing_impaired: false,
            visual_impaired: false,
            external: false,
            external_filename: None,
            ff_index: None,
            selected: false,
            channels: None,
            width: None,
            height: None,
        };
        let db = Database::open_in_memory().await.unwrap();
        let key = "kinora-stream://v1/test/series/title/1/1";
        let mut session = Session {
            layout: Layout::default(),
            identity: Arc::new(()),
            handed_off: false,
            location: key.into(),
            replay: Some(StreamReplay::Torrent {
                hash: "a".repeat(40),
                filename: "episode.mkv".into(),
            }),
            history_id: tokio::sync::oneshot::channel().1,
            last_saved: Instant::now(),
            paused_at: None,
            audio_delay: None,
            subtitle: None,
        };
        let mut snap = PlaybackSnapshot {
            location: Some(key.into()),
            position: 1740.0,
            duration: Some(3600.0),
            paused: true,
            tracks: vec![track(1, "eng"), track(2, "swe")],
            subtitle_track: Some(1),
            ..Default::default()
        };
        assert!(session.checkpoint_due(&snap));
        assert!(!session.checkpoint_due(&snap));
        snap.chapters = vec![kinora_playback::Chapter {
            title: Some("Secret".into()),
            time: 23.,
        }];
        snap.subtitle_track = Some(2);
        assert!(session.checkpoint_due(&snap));
        snap.subtitle_delay = -0.25;
        assert!(session.checkpoint_due(&snap));
        snap.audio_delay = f64::from(0.7_f32);
        assert!(session.checkpoint_due(&snap));
        assert!(!session.checkpoint_due(&snap));
        // mpv can clear the tracks just before emitting the stop event.
        snap.chapters.clear();
        snap.tracks.clear();
        snap.subtitle_track = None;
        assert!(!session.checkpoint_due(&snap));
        save_position_with(
            &db,
            key,
            &snap,
            session.replay.as_ref(),
            session.subtitle.as_ref(),
            Some(&session.layout),
        )
        .await
        .unwrap();
        let (p, source, choice, layout) = db.resume_with_layout(key).await.unwrap().unwrap();
        let layout = layout.unwrap();
        assert!(!layout.contains("Secret"));
        assert_eq!(
            Layout::previous(Some(&layout), None).unwrap().chapters,
            vec![23.]
        );
        assert_eq!(p.position_ms, 1_740_000);
        assert_eq!(p.audio_delay_ms, 700);
        assert_eq!(source, session.replay);
        let mut options = LoadOptions::default();
        SubtitleState::saved(
            p.subtitle_track.unwrap(),
            choice.as_deref(),
            p.subtitle_delay_ms,
        )
        .restore(&mut options, false);
        assert_eq!(options.subtitle_delay, -0.25);
        assert_eq!(options.subtitle_track, None);
        snap.tracks = vec![track(1, "sv"), track(2, "en")];
        assert_eq!(
            options
                .subtitle_choice
                .as_ref()
                .unwrap()
                .resolve(&snap.tracks, None),
            Some(1)
        );
        assert!(session.checkpoint_due(&snap));
        session.subtitle.unwrap().restore(&mut options, false);
        assert_eq!(options.subtitle_track, Some(None));
    }

    #[test]
    fn a_new_loopback_url_can_still_refer_to_the_same_unlabelled_tracks() {
        let replay = StreamReplay::Torrent {
            hash: "a".repeat(40),
            filename: "episode.mkv".into(),
        };
        let source = StreamSource::Direct("http://127.0.0.1:8000/new".into(), Some(replay.clone()));
        assert!(source.same_file(Some(&replay)));
        assert!(!source.same_file(Some(&StreamReplay::Torrent {
            hash: "a".repeat(40),
            filename: "other.mkv".into(),
        })));
        assert!(!StreamSource::Direct(source.url().to_owned(), None).same_file(None));
        let mut partial = PlaybackSnapshot::default();
        assert!(SubtitleState::capture(&partial).is_none());
        partial.subtitle_track = Some(2);
        assert!(SubtitleState::capture(&partial).is_none());
    }

    #[test]
    fn legacy_ids_are_only_trusted_for_the_same_file() {
        let mut options = LoadOptions::default();
        let old = SubtitleState::saved(3, None, 0);
        old.restore(&mut options, true);
        assert_eq!(options.subtitle_track, Some(Some(3)));
        old.restore(&mut options, false);
        assert_eq!(options.subtitle_track, None);
        SubtitleState::saved(-1, None, 0).restore(&mut options, false);
        assert_eq!(options.subtitle_track, Some(None));
    }

    #[test]
    fn recognises_urls() {
        assert!(is_url("https://example.com/a.mp4"));
        assert!(is_url("rtsp://camera/stream"));
        assert!(is_url("smb://nas/share/film.mkv"));
        assert!(!is_url("/home/me/film.mkv"));
        assert!(!is_url("C:\\Videos\\film.mkv"));
        assert!(!is_url("://broken"));
    }

    #[test]
    fn canonicalises_paths_and_keeps_urls() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.mkv");
        std::fs::write(&f, b"x").unwrap();
        let rel = format!("{}/./a.mkv", dir.path().display());
        assert_eq!(
            canonical_location(&rel).unwrap(),
            kinora_core::paths::canonical(&f)
                .unwrap()
                .display()
                .to_string()
        );
        assert_eq!(
            canonical_location(" https://x/y.m3u8 ").unwrap(),
            "https://x/y.m3u8"
        );
        assert!(canonical_location("").is_err());
        assert!(canonical_location(&dir.path().display().to_string()).is_err());
    }
}
