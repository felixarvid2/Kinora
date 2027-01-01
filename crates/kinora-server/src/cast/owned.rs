//! Server-owned Cast control. A login can reconnect to a session of the
//! same account. Only the original login renews its receiver capability.
pub(crate) mod rd;
mod tracks;
use super::*;
use kinora_cast::{Control, Media, Movie, SessionEnd, Subtitles, TrackChoice};
use kinora_media::{MediaProbe, StreamInfo, StreamKind};
use tokio::sync::{mpsc, watch};
use tracks::track_command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Handoff {
    target: Target,
    item: Option<i64>,
    source: Option<StreamSource>,
    // Only public catalogue identities are portable. A URL is never a checkpoint.
    location: Option<String>,
    title: Option<String>,
    position_ms: u64,
    paused: bool,
    #[serde(default)]
    queue: Vec<i64>,
    height: Option<u32>,
    language: Option<String>,
    audio_language: Option<String>,
    external_vtt: Option<String>,
    delegation: Option<rd::Request>,
    #[serde(skip)]
    plan: Option<rd::Plan>,
    #[serde(default)]
    presentation: kinora_cast::Receiver,
    #[serde(default)]
    preload: bool,
    #[serde(skip)]
    probe: Option<MediaProbe>,
    #[serde(skip)]
    sidecar: Option<(Arc<Vec<u8>>, String)>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    encoder: EncoderStatus,
    delivery: Option<&'static str>,
    reconnecting: bool,
    id: String,
    receiver: Ipv4Addr,
    location: Option<String>,
    item: Option<i64>,
    title: String,
    position_ms: u64,
    duration_ms: u64,
    paused: bool,
    buffering: bool,
    muted: bool,
    volume: f64,
    remaining: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    renew: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    auto_next: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    can_stop_after: bool,
    phase: &'static str,
    tracks: Vec<TrackChoice>,
    jumps: Vec<kinora_cast::Jump>,
    revision: u32,
}

impl View {
    fn active(&self) -> bool {
        matches!(self.phase, "starting" | "playing")
    }
}

struct Entry {
    user: i64,
    commands: mpsc::Sender<Control>,
    stop: watch::Sender<bool>,
    stop_after: watch::Sender<bool>,
    permission: Option<rd::Rights>,
    view: View,
    changed: Instant,
}

#[derive(Default)]
pub(crate) struct Sessions(Mutex<HashMap<String, Entry>>);

impl Sessions {
    pub(crate) fn overview(&self) -> Vec<serde_json::Value> {
        self.lock()
            .values()
            .filter(|e| e.view.active())
            .map(|e| {
                json!({"userId":e.user, "id":e.view.id, "phase":e.view.phase,
                "buffering":e.view.buffering, "paused":e.view.paused})
            })
            .collect()
    }

    pub(crate) fn stop(&self, id: &str) -> bool {
        self.lock()
            .get(id)
            .is_some_and(|e| e.view.active() && e.stop.send(true).is_ok())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|_, entry| entry.view.active() || entry.changed.elapsed() < IDLE);
        entries
    }

    fn update(&self, id: &str, change: impl FnOnce(&mut View)) -> Option<View> {
        let mut entries = self.lock();
        let entry = entries.get_mut(id)?;
        change(&mut entry.view);
        entry.changed = Instant::now();
        Some(entry.view.clone())
    }
}

#[derive(Deserialize)]
pub(crate) struct Options {
    capabilities: Option<bool>,
}

pub(crate) async fn list(
    State(state): State<Shared>,
    s: Session,
    Query(options): Query<Options>,
) -> Json<serde_json::Value> {
    // Older servers ignore this query and return the normal array.
    if options.capabilities == Some(true) {
        return Json(json!({"presentation":1,"preload":true,
            "delegation":state.delegations.capabilities(&s).await}));
    }
    Json(json!(
        state
            .tv
            .lock()
            .values()
            .filter(|entry| entry.user == s.user.id)
            .map(|entry| {
                let mut v = entry.view.clone();
                if entry.permission.as_ref().is_some_and(|p| !p.active()) {
                    v.renew = false;
                    v.auto_next = false;
                }
                v
            })
            .collect::<Vec<_>>()
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "action", deny_unknown_fields)]
pub(crate) enum Action {
    Pause,
    Play,
    Stop,
    StopAfterCurrent,
    RevokeDebrid,
    Seek {
        #[serde(rename = "positionMs")]
        position_ms: u64,
    },
    Volume {
        volume: u8,
    },
    Mute {
        muted: bool,
    },
    Track {
        audio: bool,
        id: Option<i64>,
        revision: u32,
    },
}

pub(crate) async fn control(
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<String>,
    Json(action): Json<Action>,
) -> ApiResult<Json<bool>> {
    let mut entries = state.tv.lock();
    let entry = entries
        .get_mut(&id)
        .filter(|e| e.user == s.user.id)
        .ok_or_else(missing)?;
    if matches!(action, Action::Stop) {
        if entry.view.active() {
            entry.stop.send_replace(true);
        } else {
            entries.remove(&id);
        }
        return Ok(Json(true));
    }
    if matches!(action, Action::RevokeDebrid)
        && entry.permission.as_ref().is_some_and(rd::Rights::active)
    {
        state.delegations.clear(s.user.id);
        return Ok(Json(true));
    }
    if matches!(action, Action::StopAfterCurrent) && entry.view.active() {
        entry.stop_after.send_replace(true);
        entry.view.auto_next = false;
        entry.view.remaining = 0;
        return Ok(Json(true));
    }
    if entry.view.phase != "playing" {
        return Err(missing());
    }
    let command = match action {
        Action::Pause => Control::Pause(true),
        Action::Play => Control::Pause(false),
        Action::Seek { position_ms } if position_ms <= entry.view.duration_ms => {
            Control::Seek(position_ms as f64 / 1000.)
        }
        Action::Volume { volume } if volume <= 100 => Control::Volume(f64::from(volume)),
        Action::Mute { muted } => Control::Mute(muted),
        Action::Track {
            audio,
            id,
            revision,
        } if revision == entry.view.revision => track_command(&entry.view.tracks, audio, id)
            .ok_or_else(|| ApiError::Invalid("Invalid TV track".into()))?,
        _ => return Err(ApiError::Invalid("Invalid remote command".into())),
    };
    entry
        .commands
        .try_send(command)
        .map_err(|_| ApiError::Busy("TV remote busy".into()))?;
    Ok(Json(true))
}

fn origin(state: &AppState, receiver: Ipv4Addr) -> ApiResult<String> {
    if !receiver.is_private() && !receiver.is_link_local() {
        return Err(ApiError::Invalid("Use the Chromecast's LAN address".into()));
    }
    let bind = state.listening.get().ok_or_else(missing)?;
    // The local route to this TV also works on hosts with multiple NICs.
    let route = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|_| missing())?;
    route.connect((receiver, 8009)).map_err(|_| missing())?;
    let IpAddr::V4(ip) = route.local_addr().map_err(|_| missing())?.ip() else {
        return Err(missing());
    };
    if (!ip.is_private() && !ip.is_link_local())
        || (!bind.ip().is_unspecified() && bind.ip().to_canonical() != ip)
    {
        return Err(ApiError::Invalid(
            "No LAN route from this server to the TV".into(),
        ));
    }
    Ok(format!("http://{ip}:{}", bind.port()))
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 24
        && tag.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

pub(crate) async fn start(
    State(state): State<Shared>,
    s: Session,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    Json(mut req): Json<Handoff>,
) -> ApiResult<Json<View>> {
    validate(&req.target)?;
    if req.item.is_some() == req.source.is_some()
        || req.queue.len() > 100
        || req.queue.iter().any(|id| *id <= 0)
        || req.item.is_some_and(|id| id <= 0)
        || (req.source.is_some() && !req.queue.is_empty())
        || req
            .location
            .as_deref()
            .is_some_and(|k| req.source.is_none() || !kinora_db::portable_catalogue_key(k))
        || req.position_ms > req.target.duration_ms
        || !(1..=86400000).contains(&req.target.duration_ms)
        || req
            .language
            .iter()
            .chain(&req.audio_language)
            .any(|s| !valid_tag(s))
    {
        return Err(ApiError::Invalid(
            "Invalid server playback selection".into(),
        ));
    }
    if let Some(source) = &req.source {
        require_tls(source, peer, &headers)?;
    }
    if let Some(access) = req.delegation.take() {
        req.plan = Some(rd::Plan::authorize(&state, &s, &mut req, access).await?);
    }
    if let Some(vtt) = req.external_vtt.take() {
        if !vtt.starts_with("WEBVTT\n")
            || vtt.len() > 8 * 1024 * 1024
            || req.target.subtitle.is_some()
        {
            return Err(ApiError::Invalid("Invalid WebVTT subtitles".into()));
        }
        let bytes = Arc::new(vtt.into_bytes());
        req.sidecar = Some((
            bytes.clone(),
            req.language.clone().unwrap_or_else(|| "und".into()),
        ));
        req.target.external = Some(bytes);
    }
    req.presentation = req
        .presentation
        .validated(Some(req.target.duration_ms as f64 / 1000.));
    let receiver = req.target.receiver;
    let base = origin(&state, receiver)?;
    let title = match req.item {
        Some(id) => s.db.item_detail(id).await?.summary.title,
        None => req
            .title
            .take()
            .filter(|t| t.len() <= 300 && !t.contains("://") && !t.contains(['\n', '\r']))
            .unwrap_or_else(|| "Kinora Streams".into()),
    };
    let view = View {
        encoder: Default::default(),
        delivery: None,
        reconnecting: false,
        id: auth::new_token(),
        receiver,
        location: req.location.clone(),
        item: req.item,
        title,
        position_ms: req.position_ms,
        duration_ms: req.target.duration_ms,
        paused: req.paused,
        buffering: false,
        muted: false,
        volume: 100.,
        remaining: req.queue.len(),
        renew: req.plan.as_ref().is_some_and(|p| p.renew),
        auto_next: req.plan.as_ref().is_some_and(|p| p.next),
        can_stop_after: !req.queue.is_empty(),
        phase: "starting",
        tracks: vec![],
        jumps: req.presentation.jumps.clone(),
        revision: 0,
    };
    let (commands, rx) = mpsc::channel(16);
    let (stop, cancelled) = watch::channel(false);
    let (stop_after, last_item) = watch::channel(false);
    {
        let mut entries = state.tv.lock();
        entries.retain(|_, entry| {
            entry.view.active() || entry.user != s.user.id || entry.view.receiver != receiver
        });
        if entries.len() >= 128
            || entries
                .values()
                .any(|e| e.view.active() && e.view.receiver == receiver)
            || entries
                .values()
                .filter(|e| e.user == s.user.id && e.view.active())
                .count()
                >= 3
        {
            return Err(ApiError::Busy(
                "TV already in use or too many sessions".into(),
            ));
        }
        entries.insert(
            view.id.clone(),
            Entry {
                user: s.user.id,
                view: view.clone(),
                commands,
                stop,
                stop_after,
                permission: req.plan.as_ref().map(rd::Plan::rights),
                changed: Instant::now(),
            },
        );
    }
    let mut session = Playback {
        state,
        s,
        id: view.id.clone(),
        base,
        rx,
        cancelled,
        last_item,
    };
    tokio::spawn(async move {
        let rd = matches!(req.source, Some(StreamSource::Rd { .. }));
        let result = session.play(req).await;
        let cancelled = *session.cancelled.borrow();
        session.state.tv.update(&session.id, |v| {
            v.phase = match result {
                _ if cancelled => "stopped",
                Ok(true) => "finished",
                Ok(false) => "stopped",
                // A failed control reconnect is not an expired RD+ link.
                Err(_) if rd && !v.reconnecting => "needs_phone",
                Err(_) => "failed",
            };
            v.buffering = false;
        });
    });
    Ok(Json(view))
}

struct Playback {
    state: Shared,
    s: Session,
    id: String,
    base: String,
    rx: mpsc::Receiver<Control>,
    cancelled: watch::Receiver<bool>,
    last_item: watch::Receiver<bool>,
}

struct Lease {
    state: Shared,
    hash: Vec<u8>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.state.casts.lock().remove(&self.hash);
    }
}

impl Handoff {
    // An audio-only change reuses the active subtitle selection. Missing
    // language metadata must not remove its rendition from the new master.
    fn subtitle_language(&self) -> Option<String> {
        (self.target.external.is_some() || self.target.subtitle.is_some())
            .then(|| self.language.clone().unwrap_or_else(|| "und".to_string()))
    }

    async fn prepare(&mut self, state: &Shared, s: &Session) -> ApiResult<String> {
        let target = self.target.clone();
        let language = self.subtitle_language();
        let grant = if let Some(item) = self.item {
            open_library(state, s.clone(), item, target, language).await?
        } else {
            prepare_stream(
                state,
                s.clone(),
                StreamRequest {
                    target,
                    language,
                    source: self.source.take().ok_or_else(missing)?,
                    height: self.height.unwrap_or(1080),
                    position_ms: self.position_ms,
                },
            )
            .await?
        };
        grant.0["key"]
            .as_str()
            .map(String::from)
            .ok_or_else(missing)
    }

    async fn advance(&mut self, db: &Database, item: i64) -> ApiResult<String> {
        use kinora_core::language::{canonical, compatible};
        let detail = db.item_detail(item).await?;
        let (file, _) = db.playable_file(item).await?;
        let info = detail
            .files
            .iter()
            .find(|f| f.file.id == file)
            .ok_or_else(missing)?;
        self.target.duration_ms = info
            .file
            .duration_ms
            .filter(|ms| *ms > 0)
            .ok_or_else(missing)? as u64;
        let choose = |kind: &str, tag: Option<&str>| {
            let tag = canonical(tag?);
            info.streams
                .iter()
                .filter(|t| t.kind == kind)
                .filter_map(|t| {
                    let lang = canonical(t.language.as_deref()?);
                    if !compatible(&lang, &tag) {
                        return None;
                    }
                    if kind == "subtitle"
                        && !t.codec.as_deref().is_some_and(kinora_cast::bitmap_subtitle)
                        && !matches!(
                            t.codec.as_deref(),
                            Some("subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text")
                        )
                    {
                        return None;
                    }
                    Some(((lang == tag, t.is_default), t.stream_index as u32))
                })
                .max_by_key(|(priority, _)| *priority)
                .map(|(_, i)| i)
        };
        self.target.audio = choose("audio", self.audio_language.as_deref());
        self.target.subtitle = choose("subtitle", self.language.as_deref());
        self.target.burn_in = false; // open_library resolves the new track's codec.
        self.target.external = None;
        self.sidecar = None;
        self.probe = None;
        self.presentation.artwork = None;
        self.presentation.jumps.clear();
        self.presentation.tracks.clear();
        self.item = Some(item);
        self.position_ms = 0;
        self.paused = false;
        Ok(detail.summary.title)
    }
}

/// What the TV can play as it is, sent by the same engine as from the app.
struct Copied {
    movie: Movie,
    media: Media,
    // Transferred cues, read when the session starts.
    _text: Option<tempfile::NamedTempFile>,
}

/// Look at the actual streams: a torrent or link has no library entry. The
/// input is untrusted, so no manifests and no protocols but the reader's own.
async fn streams(source: &str) -> Option<MediaProbe> {
    let mut command = tokio::process::Command::new(kinora_media::tool_path("ffprobe"));
    command
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            if source.starts_with("http://") {
                "http,tcp"
            } else {
                "file"
            },
            "-format_whitelist",
            "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpegts,mpeg,flv,ogg,asf",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(source)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(20), command.output())
        .await
        .ok()?
        .ok()?;
    output
        .status
        .success()
        .then(|| kinora_media::probe::parse(&output.stdout).ok())?
}

/// A Cast model name does not tell us what the active receiver can play.
/// Try one real, codec-labelled LOAD for Main/Main 10 and require the TV
/// to confirm the playback clock before accepting that delivery.
fn copyable(video: &StreamInfo, limit: u32) -> bool {
    let (width, height) = match (
        video.codec.as_deref(),
        video.profile.as_deref(),
        video.bit_depth,
    ) {
        (Some("h264"), Some("Constrained Baseline" | "Baseline" | "Main" | "High"), Some(8)) => {
            (1920, 1080)
        }
        (Some("hevc"), Some("Main"), Some(8)) | (Some("hevc"), Some("Main 10"), Some(8 | 10))
            if video.hdr.as_deref() != Some("Dolby Vision") =>
        {
            (3840, 2160)
        }
        _ => return false,
    };
    video.width.is_some_and(|w| (1..=width).contains(&w))
        && video
            .height
            .is_some_and(|h| (1..=i64::from(limit.min(height))).contains(&h))
}

/// `None` when the video has to be encoded.
fn copied(
    cache: PathBuf,
    source: String,
    target: &Target,
    req: &Handoff,
    title: String,
    probe: &MediaProbe,
) -> Option<Copied> {
    if target.burn_in {
        return None;
    }
    let video = probe.video()?;
    if !copyable(video, req.height.unwrap_or(2160)) {
        return None;
    }
    let audio = probe.streams.iter().find(|s| {
        s.kind == StreamKind::Audio && target.audio.is_none_or(|i| s.index == i64::from(i))
    });
    if audio.is_none() && target.audio.is_some() {
        return None;
    }
    let mut text = None;
    let subtitles = if let Some(vtt) = &target.external {
        std::fs::create_dir_all(&cache).ok()?;
        let file = tempfile::Builder::new()
            .suffix(".vtt")
            .tempfile_in(&cache)
            .ok()?;
        std::fs::write(file.path(), vtt.as_slice()).ok()?;
        let source = file.path().to_str()?.to_owned();
        text = Some(file);
        Some((source, None))
    } else {
        target.subtitle.map(|i| (source.clone(), Some(i)))
    }
    .map(|(source, index)| Subtitles {
        source,
        index,
        language: req.language.clone().unwrap_or_else(|| "und".into()),
        delay: target.delay_ms as f64 / 1000.,
    });
    Some(Copied {
        media: Media {
            video: video.codec.clone()?,
            width: video.width?,
            height: video.height?,
            video_index: u32::try_from(video.index).ok(),
            audio_index: audio.and_then(|a| u32::try_from(a.index).ok()),
            audio: audio.and_then(|a| a.codec.clone()),
            channels: audio.and_then(|a| a.channels),
            audio_delay: target.audio_delay_ms as f64 / 1000.,
            duration: Some(target.duration_ms as f64 / 1000.),
            cache,
            ..Default::default()
        },
        movie: Movie {
            receiver: req.presentation.clone(),
            source,
            title,
            position: req.position_ms as f64 / 1000.,
            paused: req.paused,
            subtitles,
        },
        _text: text,
    })
}

struct Checkpoint<'a> {
    db: &'a Database,
    file: Option<i64>,
    location: Option<String>,
    target: &'a Target,
    item: Option<i64>,
}

impl Checkpoint<'_> {
    async fn save(&self, view: &View, finished: bool) -> ApiResult<()> {
        let Some(location) = &self.location else {
            return Ok(());
        };
        let duration = Some(view.duration_ms as i64);
        if finished {
            self.db.clear_position(location).await?;
            let history = self.db.start_history(location, Some(&view.title)).await?;
            self.db
                .finish_history(
                    history,
                    view.duration_ms as i64,
                    duration,
                    true,
                    Some(&view.title),
                )
                .await?;
            // finish_history increments the count. Only then clear resume
            // points for alternate files (set_watched has a minimum of one).
            if let Some(item) = self.item {
                self.db.set_watched(item, true).await?;
            }
        } else if view.position_ms > 0 {
            self.db
                .save_position(&PositionUpdate {
                    location,
                    file_id: self.file,
                    position_ms: view.position_ms as i64,
                    duration_ms: duration,
                    audio_track: self.target.audio.map(i64::from),
                    subtitle_track: self.target.subtitle.map(i64::from),
                    subtitle_delay_ms: self.target.delay_ms,
                    audio_delay_ms: self.target.audio_delay_ms,
                })
                .await?;
        }
        Ok(())
    }
}

impl Playback {
    async fn play(&mut self, mut req: Handoff) -> ApiResult<bool> {
        let queue = std::mem::take(&mut req.queue);
        let mut next = queue.into_iter();
        loop {
            if *self.cancelled.borrow()
                || self.s.db.session_user(&self.s.token_hash).await?.is_none()
            {
                return Ok(false);
            }
            let advancing = matches!(req.source, Some(StreamSource::PreparedRd(_)));
            let mut key = tokio::select! {
                _ = self.cancelled.changed() => return Ok(false),
                key = req.prepare(&self.state, &self.s) => key?,
            };
            let mut lease = Lease {
                state: self.state.clone(),
                hash: auth::token_hash(&key),
            };
            if advancing
                && let Some(plan) = req.plan.as_ref()
                && !plan.may_start().await
            {
                return Ok(true);
            }
            let warm = req
                .preload
                .then(|| next.as_slice().first().copied())
                .flatten();
            let result = loop {
                let change = self.run_one(&mut req, &lease, &key, warm).await?;
                match change {
                    SessionEnd::Finished => break true,
                    // Server-owned sessions always use the adaptive ladder.
                    SessionEnd::Stopped | SessionEnd::Quality(_) => break false,
                    SessionEnd::Audio(_) | SessionEnd::Subtitle(_) => {}
                }
                if *self.cancelled.borrow()
                    || self.s.db.session_user(&self.s.token_hash).await?.is_none()
                {
                    return Ok(false);
                }
                let scene = self
                    .state
                    .tv
                    .update(&self.id, |v| {
                        v.phase = "starting";
                        v.buffering = true;
                    })
                    .ok_or_else(missing)?;
                req.switch(change)?;
                req.position_ms = scene.position_ms;
                req.paused = scene.paused;
                key = lease.replace(&self.s.token_hash, &req)?;
            };
            drop(lease);
            if !result || *self.cancelled.borrow() {
                return Ok(false);
            }
            if *self.last_item.borrow() {
                return Ok(true);
            }
            let title = if let Some(item) = next.next() {
                req.advance(&self.s.db, item).await?
            } else if let Some(mut plan) = req.plan.take() {
                let result = tokio::select! {
                    _=self.cancelled.changed()=>return Ok(false),
                    _=self.last_item.changed()=>return Ok(true),
                    result=tokio::time::timeout(Duration::from_secs(40),plan.advance(&mut req))=>result,
                };
                let Some(title) = result.map_err(|_| missing())?? else {
                    return Ok(true);
                };
                req.plan = Some(plan);
                title
            } else {
                return Ok(true);
            };
            if *self.last_item.borrow() {
                return Ok(true);
            }
            self.state.tv.update(&self.id, |v| {
                v.item = req.item;
                v.location.clone_from(&req.location);
                v.title = title;
                v.duration_ms = req.target.duration_ms;
                v.position_ms = 0;
                v.remaining = next.len();
                v.paused = false;
                v.phase = "starting";
                v.tracks.clear();
                v.jumps.clear();
            });
        }
    }

    async fn run_one(
        &mut self,
        req: &mut Handoff,
        lease: &Lease,
        key: &str,
        warm: Option<i64>,
    ) -> ApiResult<SessionEnd> {
        // Commands for a previous episode or rendition are obsolete.
        while self.rx.try_recv().is_ok() {}
        let (target, input, encoder) = self
            .state
            .casts
            .lock()
            .get(&lease.hash)
            .map(|grant| {
                (
                    grant.target.clone(),
                    grant.input.clone(),
                    grant.encoder.clone(),
                )
            })
            .ok_or_else(missing)?;
        let (file, location) = if let Some(item) = req.item {
            let (id, path) = self.s.db.playable_file(item).await?;
            (Some(id), Some(path))
        } else {
            (None, req.location.clone())
        };
        let source = match &*input {
            Input::Library { .. } => location.clone().ok_or_else(missing)?,
            Input::Rd(stream) => stream.url().to_owned(),
            Input::Torrent(stream) => stream.url().to_owned(),
            #[cfg(test)]
            Input::TestReader(url) => url.clone(),
        };
        req.target = target.clone();
        if req.probe.is_none() {
            req.probe = tokio::select! {
                _=self.cancelled.changed()=>return Ok(SessionEnd::Stopped),
                probe=streams(&source)=>probe,
            };
        }
        req.presentation.tracks = req.choices();
        let checkpoint = Checkpoint {
            db: &self.s.db,
            file,
            location,
            target: &target,
            item: req.item,
        };
        let tv = &self.state.tv;
        let id = &self.id;
        let initial = tv
            .update(id, |v| {
                v.encoder = encoder;
                v.duration_ms = target.duration_ms;
                v.tracks = req.presentation.tracks.clone();
                v.revision = v.revision.wrapping_add(1);
            })
            .ok_or_else(missing)?;
        let mut movie = Movie {
            receiver: req.presentation.clone(),
            source: String::new(),
            subtitles: None,
            position: req.position_ms as f64 / 1000.,
            paused: req.paused,
            title: initial.title.clone(),
        };
        let url = format!("{}/api/cast/{key}", self.base);
        let cache = scratch(&self.state).join("cast");
        let open_copy = async {
            let copy = copied(
                cache,
                source,
                &target,
                req,
                initial.title,
                req.probe.as_ref()?,
            )?;
            match copy
                .movie
                .cast_copied(target.receiver, copy.media, |_| {})
                .await
            {
                Ok(session) => {
                    tracing::info!("casting the original video");
                    Some(session)
                }
                Err(_) => {
                    tracing::warn!("the TV did not start the original video; encoding");
                    None
                }
            }
        };
        let mut original = tokio::select! {
            _ = self.cancelled.changed() => return Ok(SessionEnd::Stopped),
            copy = open_copy => copy,
        };
        let mut cancelled = self.cancelled.clone();
        let monitor = async {
            let mut last = None;
            let mut warm = warm;
            let mut pulse = tokio::time::interval(Duration::from_secs(3));
            loop {
                tokio::select! {
                    _ = cancelled.changed() => break,
                    _ = pulse.tick() => {}
                }
                if !matches!(
                    self.s.db.session_user(&self.s.token_hash).await,
                    Ok(Some(_))
                ) {
                    break;
                }
                {
                    let mut grants = self.state.casts.lock();
                    let Some(grant) = grants.get_mut(&lease.hash) else {
                        break;
                    };
                    grant.last = Instant::now();
                }
                let Some(view) = tv.update(id, |_| {}) else {
                    break;
                };
                if last != Some(view.position_ms) {
                    if checkpoint.save(&view, false).await.is_err() {
                        break;
                    }
                    last = Some(view.position_ms);
                }
                if !view.paused
                    && !view.buffering
                    && view.phase == "playing"
                    && (8_000..=60_000).contains(&view.duration_ms.saturating_sub(view.position_ms))
                    && !*self.last_item.borrow()
                    && let Some(item) = warm.take()
                {
                    // This monitor is polled alongside the live player. A
                    // slow volume must not block commands, logout or STOP.
                    tokio::select! {
                        _=cancelled.changed()=>break,
                        _=tokio::time::timeout(Duration::from_secs(2),warm_library(&self.s.db,item))=>{}
                    }
                }
            }
        };
        tokio::pin!(monitor);
        // Keep the receiver capability, torrent reader, text and queue
        // through a single format change. A second failure ends the item.
        let result = loop {
            let copying = original.is_some();
            let session = if let Some(session) = original.take() {
                session
            } else {
                if *self.cancelled.borrow()
                    || self.s.db.session_user(&self.s.token_hash).await?.is_none()
                    || !self.state.casts.lock().contains_key(&lease.hash)
                {
                    return Ok(SessionEnd::Stopped);
                }
                tokio::select! {
                    _ = self.cancelled.changed() => return Ok(SessionEnd::Stopped),
                    result = movie.cast_from_server(target.receiver, &url,
                        Some(target.duration_ms as f64 / 1000.), true, |_| {}) =>
                        result.map_err(|_| missing())?,
                }
            };
            tv.update(id, |v| {
                v.phase = "playing";
                v.delivery = Some(if copying { "remux" } else { "encode" });
                v.reconnecting = false;
                v.buffering = session.status.buffering;
                v.paused = session.status.paused;
            });
            let result = session
                .run_until(&mut self.rx, &mut monitor, |status| {
                    tv.update(id, |v| {
                        v.position_ms =
                            ((status.position * 1000.).round() as u64).min(v.duration_ms);
                        v.paused = status.paused;
                        v.reconnecting = status.reconnecting;
                        v.buffering = status.buffering || status.recovering;
                        v.volume = status.volume;
                        v.muted = status.muted;
                    });
                })
                .await;

            // Never take over another sender, restart a stopped movie or
            // retry an authentication/connection failure as a codec error.
            if !copying
                || !result
                    .as_ref()
                    .is_err_and(|e| e.is::<kinora_cast::LoadRejected>())
            {
                break result;
            }
            let view = tv.update(id, |v| v.buffering = true).ok_or_else(missing)?;
            if *self.cancelled.borrow()
                || self.s.db.session_user(&self.s.token_hash).await?.is_none()
            {
                return Ok(SessionEnd::Stopped);
            }
            checkpoint.save(&view, false).await?;
            movie.position = view.position_ms as f64 / 1000.;
            movie.paused = view.paused;
            tracing::warn!("original video interrupted; resuming with server encoding");
        };
        let finished = matches!(result, Ok(SessionEnd::Finished));
        if let Some(view) = tv.update(id, |v| {
            if finished {
                v.position_ms = v.duration_ms;
            }
        }) && self.s.db.session_user(&self.s.token_hash).await?.is_some()
        {
            checkpoint.save(&view, finished).await?;
        }
        result.map_err(|_| missing())
    }
}

// Prime the OS page cache for the next authorised local item only. No
// second decoder, torrent reader, stored bytes or early progress writes.
async fn warm_library(db: &Database, item: i64) -> ApiResult<u64> {
    let (_, path) = db.playable_file(item).await?;
    if !Path::new(&path).is_absolute()
        || kinora_core::remote::is_remote(&path)
        || !tokio::fs::metadata(&path).await.is_ok_and(|f| f.is_file())
    {
        return Err(missing());
    }
    let file = tokio::fs::File::open(path).await.map_err(|_| missing())?;
    tokio::io::copy(&mut file.take(2 * 1024 * 1024), &mut tokio::io::sink())
        .await
        .map_err(|_| missing())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(dir: &Path, name: &str, format: &str) -> Option<String> {
        let path = dir.join(name);
        let made = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=24:duration=6")
            .args(["-f", "lavfi", "-i", "sine=duration=6", "-c:v", "libx264"])
            .args(["-preset", "ultrafast", "-pix_fmt", format, "-c:a", "aac"])
            .arg(&path)
            .status()
            .ok()?;
        assert!(made.success());
        Some(path.to_str()?.to_owned())
    }

    pub(super) fn request(height: Option<u32>) -> Handoff {
        serde_json::from_value(json!({
            "target": {"receiver": "192.168.1.5", "durationMs": 6000, "audio": 1},
            "item": 1, "positionMs": 2000, "paused": false, "height": height, "language": "sv",
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn copy_checks_profiles_dimensions_and_requested_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let Some(plain) = film(dir.path(), "plain.mkv", "yuv420p") else {
            eprintln!("FFmpeg missing");
            return;
        };
        let cache = dir.path().join("cache");
        let open = async |source: &str, req: &Handoff| {
            copied(
                cache.clone(),
                source.into(),
                &req.target,
                req,
                "Film".into(),
                &streams(source).await?,
            )
        };
        let probe = streams(&plain).await.unwrap();
        let mut video = probe.video().unwrap().clone();
        video.codec = Some("hevc".into());
        video.profile = Some("Main 10".into());
        video.width = Some(3840);
        video.height = Some(2160);
        video.bit_depth = Some(10);
        assert!(copyable(&video, 2160));
        assert!(!copyable(&video, 1080));
        video.hdr = Some("Dolby Vision".into());
        assert!(!copyable(&video, 2160));
        video.hdr = None;
        video.bit_depth = Some(12);
        assert!(!copyable(&video, 2160));
        video.bit_depth = Some(8);
        video.profile = Some("Main".into());
        assert!(copyable(&video, 2160));
        video.codec = Some("h264".into());
        assert!(!copyable(&video, 2160));
        let copy = open(&plain, &request(None)).await.unwrap();
        assert_eq!((copy.media.height, copy.media.audio_index), (180, Some(1)));
        assert_eq!(copy.movie.position, 2.);
        // A lower quality was asked for, or the video needs a decoder few have.
        assert!(open(&plain, &request(Some(144))).await.is_none());
        let studio = film(dir.path(), "studio.mkv", "yuv422p").unwrap();
        assert!(open(&studio, &request(None)).await.is_none());
        // A track that is not there must not turn into another one.
        let mut req = request(None);
        req.target.audio = Some(7);
        assert!(open(&plain, &req).await.is_none());
    }

    #[tokio::test]
    async fn transferred_cues_live_as_long_as_the_session_needs_them() {
        let dir = tempfile::tempdir().unwrap();
        let Some(plain) = film(dir.path(), "plain.mkv", "yuv420p") else {
            return;
        };
        let mut req = request(None);
        req.target.delay_ms = -500;
        req.target.external = Some(Arc::new(
            b"WEBVTT\n\n00:01.000 --> 00:02.000\nHej\n".to_vec(),
        ));
        let probe = streams(&plain).await.unwrap();
        let copy = copied(
            dir.path().join("cache"),
            plain,
            &req.target,
            &req,
            "Film".into(),
            &probe,
        )
        .unwrap();
        let text = copy.movie.subtitles.clone().unwrap();
        assert_eq!((text.delay, text.index), (-0.5, None));
        assert!(
            std::fs::read_to_string(&text.source)
                .unwrap()
                .contains("Hej")
        );
        drop(copy);
        assert!(!Path::new(&text.source).exists());
    }

    #[tokio::test]
    async fn a_playlist_posing_as_a_film_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        if film(dir.path(), "secret.ts", "yuv420p").is_none() {
            return;
        }
        let list = dir.path().join("film.mkv");
        std::fs::write(
            &list,
            "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nsecret.ts\n#EXT-X-ENDLIST\n",
        )
        .unwrap();
        assert!(streams(list.to_str().unwrap()).await.is_none());
    }
}
