//! Server-owned Cast control. A login can reconnect to a session of the
//! same account. Only the original login renews its receiver capability.
use super::*;
use kinora_cast::{Control, Movie, SessionEnd};
use tokio::sync::{mpsc, watch};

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
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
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
    phase: &'static str,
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
    view: View,
    changed: Instant,
}

#[derive(Default)]
pub(crate) struct Sessions(Mutex<HashMap<String, Entry>>);

impl Sessions {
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

pub(crate) async fn list(State(state): State<Shared>, s: Session) -> Json<Vec<View>> {
    Json(
        state
            .tv
            .lock()
            .values()
            .filter(|entry| entry.user == s.user.id)
            .map(|entry| entry.view.clone())
            .collect(),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "action", deny_unknown_fields)]
pub(crate) enum Action {
    Pause,
    Play,
    Stop,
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
    if let Some(vtt) = req.external_vtt.take() {
        if !vtt.starts_with("WEBVTT\n")
            || vtt.len() > 8 * 1024 * 1024
            || req.target.subtitle.is_some()
        {
            return Err(ApiError::Invalid("Invalid WebVTT subtitles".into()));
        }
        req.target.external = Some(Arc::new(vtt.into_bytes()));
    }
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
        phase: "starting",
    };
    let (commands, rx) = mpsc::channel(16);
    let (stop, cancelled) = watch::channel(false);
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
    };
    tokio::spawn(async move {
        let rd = matches!(req.source, Some(StreamSource::Rd { .. }));
        let result = session.play(req).await;
        let phase = if *session.cancelled.borrow() {
            "stopped"
        } else {
            match result {
                Ok(true) => "finished",
                Ok(false) => "stopped",
                Err(_) if rd => "needs_phone",
                Err(_) => "failed",
            }
        };
        session.state.tv.update(&session.id, |v| {
            v.phase = phase;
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
    async fn prepare(&mut self, state: &Shared, s: &Session) -> ApiResult<String> {
        let target = self.target.clone();
        let language = (target.external.is_some() || target.subtitle.is_some())
            .then(|| self.language.clone().unwrap_or_else(|| "und".to_string()));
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
        self.target.external = None;
        self.item = Some(item);
        self.position_ms = 0;
        self.paused = false;
        Ok(detail.summary.title)
    }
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
            if let Some(item) = self.item {
                self.db.set_watched(item, true).await?;
            }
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
            let key = tokio::select! {
                _ = self.cancelled.changed() => return Ok(false),
                key = req.prepare(&self.state, &self.s) => key?,
            };
            let lease = Lease {
                state: self.state.clone(),
                hash: auth::token_hash(&key),
            };
            let result = self.run_one(&req, &lease, &key).await?;
            drop(lease);
            if !result || *self.cancelled.borrow() {
                return Ok(false);
            }
            let Some(item) = next.next() else {
                return Ok(true);
            };
            let title = req.advance(&self.s.db, item).await?;
            self.state.tv.update(&self.id, |v| {
                v.item = Some(item);
                v.title = title;
                v.duration_ms = req.target.duration_ms;
                v.position_ms = 0;
                v.remaining = next.len();
                v.paused = false;
                v.phase = "starting";
            });
        }
    }

    async fn run_one(&mut self, req: &Handoff, lease: &Lease, key: &str) -> ApiResult<bool> {
        let target = self
            .state
            .casts
            .lock()
            .get(&lease.hash)
            .ok_or_else(missing)?
            .target
            .clone();
        let (file, location) = if let Some(item) = req.item {
            let (id, path) = self.s.db.playable_file(item).await?;
            (Some(id), Some(path))
        } else {
            (None, req.location.clone())
        };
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
                v.duration_ms = target.duration_ms;
            })
            .ok_or_else(missing)?;
        let movie = Movie {
            source: String::new(),
            subtitles: None,
            position: req.position_ms as f64 / 1000.,
            paused: req.paused,
            title: initial.title,
        };
        let url = format!("{}/api/cast/{key}", self.base);
        let session = tokio::select! {
            _ = self.cancelled.changed() => return Ok(false),
            result = movie.cast_from_server(target.receiver, &url, Some(target.duration_ms as f64 / 1000.), true, |_| {}) =>
                result.map_err(|_| missing())?,
        };
        tv.update(id, |v| v.phase = "playing");
        let monitor = async {
            let mut last = None;
            let mut pulse = tokio::time::interval(Duration::from_secs(3));
            loop {
                tokio::select! {
                    _ = self.cancelled.changed() => break,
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
            }
        };
        let result = session
            .run_until(&mut self.rx, monitor, |status| {
                tv.update(id, |v| {
                    v.position_ms = ((status.position * 1000.).round() as u64).min(v.duration_ms);
                    v.paused = status.paused;
                    v.buffering = status.buffering || status.recovering;
                    v.volume = status.volume;
                    v.muted = status.muted;
                });
            })
            .await;
        let finished = matches!(result, Ok(SessionEnd::Finished));
        if let Some(view) = tv.update(id, |v| {
            if finished {
                v.position_ms = v.duration_ms;
            }
        }) && self.s.db.session_user(&self.s.token_hash).await?.is_some()
        {
            checkpoint.save(&view, finished).await?;
        }
        result.map_err(|_| missing())?;
        Ok(finished)
    }
}
