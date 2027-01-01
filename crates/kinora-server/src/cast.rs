//! On-demand HLS for Cast and the server web player. Clients choose items, never paths.
//! Encode only requested intervals, so seeking to 29:00 costs one segment.
pub(super) mod owned;
#[cfg(test)]
mod picture_tests;
pub(crate) mod web;
use super::*;
use kinora_network::debrid::DebridStream;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

enum Input {
    Library {
        item: i64,
        file: i64,
    },
    Rd(DebridStream),
    Torrent(kinora_torrent::CastStream),
    #[cfg(test)]
    TestReader(String),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum StreamSource {
    Rd {
        link: String,
        #[serde(skip)]
        identity: Option<kinora_network::debrid::CastIdentity>,
        #[serde(skip)]
        renew: Option<kinora_network::debrid::CastRenewal>,
    },
    #[serde(skip)]
    PreparedRd(DebridStream),
    Torrent {
        torrent: kinora_torrent::CastTorrent,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct StreamRequest {
    target: Target,
    source: StreamSource,
    position_ms: u64,
    height: u32,
    language: Option<String>,
}

const PART: u64 = 4000;
const IDLE: Duration = Duration::from_secs(300);
const HLS: &str = "application/vnd.apple.mpegurl";

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Target {
    receiver: Ipv4Addr,
    duration_ms: u64,
    audio: Option<u32>,
    subtitle: Option<u32>,
    #[serde(default)]
    burn_in: bool,
    #[serde(default)]
    delay_ms: i64,
    #[serde(default)]
    audio_delay_ms: i64,
    #[serde(skip)]
    external: Option<Arc<Vec<u8>>>,
}
// The receiver fetches segments directly. Share just the encoder state
// with its own remote so a 503 isn't mistaken for a missing source.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct EncoderState {
    busy: bool,
    failed: bool,
    first_ms: Option<u64>,
}

#[derive(Default, Clone)]
struct EncoderStatus(Arc<Mutex<EncoderState>>);

impl EncoderStatus {
    fn lock(&self) -> std::sync::MutexGuard<'_, EncoderState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Serialize for EncoderStatus {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.lock().serialize(serializer)
    }
}

#[derive(Clone)]
struct Grant {
    encoder: EncoderStatus,
    target: Target,
    owner: Vec<u8>,
    input: Arc<Input>,
    language: Option<String>,
    _permit: Option<Arc<tokio::sync::OwnedSemaphorePermit>>,
    height: u32,
    last: Instant,
    // Limit a receiver to one encoding at a time, even on parallel fetches.
    slot: Arc<tokio::sync::Mutex<RecentParts>>,
}

// A receiver can retry the same segment on a new connection. Keep a
// bounded window per capability, never shared across sessions or qualities.
#[derive(Default)]
struct RecentParts {
    parts: std::collections::VecDeque<(String, axum::body::Bytes)>,
    text: Option<(u64, Vec<u8>)>,
}

impl RecentParts {
    fn remember(&mut self, name: String, data: axum::body::Bytes) {
        const LIMIT: usize = 4 * 1024 * 1024;
        if data.len() > LIMIT || name.len() > 40 {
            return;
        }
        while self.parts.len() >= 4
            || self.parts.iter().map(|(_, p)| p.len()).sum::<usize>() + data.len() > LIMIT
        {
            self.parts.pop_front();
        }
        self.parts.push_back((name, data));
    }
}
const TEXT_PARTS: u64 = 4;

fn text_segment(index: u64, delay_ms: i64, output: &[u8]) -> axum::body::Bytes {
    let start = (index * PART) as f64 / 1000.;
    let mut vtt = String::from("WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:0\n\n");
    kinora_media::webvtt::append_cues(
        &mut vtt,
        output,
        -(delay_ms as f64) / 1000.,
        start,
        start + PART as f64 / 1000.,
    );
    vtt.into_bytes().into()
}

// FFmpeg -t can scan to EOF waiting for the next sparse subtitle even
// when a second video output has finished. Follow the copied video packet
// timestamps instead. Let FFmpeg flush any queued text before closing.
async fn reached_window(
    clock: &mut (impl tokio::io::AsyncBufRead + Unpin),
    until_ms: i64,
) -> std::io::Result<bool> {
    use tokio::io::AsyncBufReadExt;
    let mut unit = None;
    let mut line = String::new();
    while clock.read_line(&mut line).await? != 0 {
        if let Some((num, den)) = line
            .trim()
            .strip_prefix("#tb 0: ")
            .and_then(|v| v.split_once('/'))
        {
            unit = num
                .parse::<f64>()
                .ok()
                .zip(den.parse::<f64>().ok())
                .filter(|(n, d)| *n > 0. && *d > 0.)
                .map(|(n, d)| 1000. * n / d);
        } else if line.starts_with("0,")
            && let Some((pts, scale)) = line
                .split(',')
                .nth(2)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .zip(unit)
            && pts as f64 * scale >= until_ms as f64
        {
            return Ok(true);
        }
        line.clear();
    }
    Ok(false)
}

fn text_outputs(command: &mut tokio::process::Command, subtitle: u32) {
    command.args([
        "-map",
        &format!("0:{}", subtitle),
        "-c:s",
        "webvtt",
        "-f",
        "webvtt",
        "-flush_packets",
        "1",
        "pipe:1",
        "-map",
        "0:v:0",
        "-c:v",
        "copy",
        "-flush_packets",
        "1",
        "-f",
        "framecrc",
        "pipe:2",
    ]);
}

// A missing or ignored 'q' used to keep the receiver's single encoder
// slot busy up to EOF (19 s at 42:08 in a 61-minute input at 60x).
// Only shorten shutdown after the video clock confirms the full subtitle
// window, including its reorder margin. Keep draining both pipes.
async fn encode_part(
    command: &mut tokio::process::Command,
    stop_ms: Option<i64>,
) -> std::io::Result<Vec<u8>> {
    use std::process::Stdio;
    use tokio::io::{AsyncWriteExt, BufReader};
    const MAX: u64 = 12 * 1024 * 1024;
    let control = || {
        if stop_ms.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        }
    };
    let mut child = command
        .kill_on_drop(true)
        .stdout(Stdio::piped())
        .stdin(control())
        .stderr(control())
        .spawn()?;
    let mut stdout = child.stdout.take().unwrap().take(MAX + 1);
    let read = async {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await?;
        if bytes.is_empty() || bytes.len() as u64 > MAX {
            return Err(std::io::Error::other("Invalid Cast segment size"));
        }
        Ok(bytes)
    };
    let finish = async {
        if let Some(end) = stop_ms {
            let mut clock = BufReader::new(child.stderr.take().unwrap());
            if reached_window(&mut clock, end).await? {
                // A short file can finish just as we send the quit command.
                let _ = child.stdin.take().unwrap().write_all(b"q\n").await;
                let drain = async {
                    tokio::io::copy(&mut clock, &mut tokio::io::sink()).await?;
                    child.wait().await
                };
                match tokio::time::timeout(Duration::from_millis(750), drain).await {
                    Ok(status) => return status.map(Some),
                    Err(_) => {
                        child.kill().await?;
                        return Ok(None);
                    }
                }
            }
        }
        child.wait().await.map(Some)
    };
    let (bytes, status) = tokio::try_join!(read, finish)?;
    // WebVTT has no trailer. Every cue is flushed as it is written, so
    // complete output can be used after a forced stop past the window.
    let valid = match status {
        Some(status) => status.success(),
        None => bytes.starts_with(b"WEBVTT\n") && bytes.ends_with(b"\n"),
    };
    if !valid {
        return Err(std::io::Error::other("Cast segment failed"));
    }
    Ok(bytes)
}

#[derive(Default)]
pub(super) struct Grants(Mutex<HashMap<Vec<u8>, Grant>>);
impl Grants {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Vec<u8>, Grant>> {
        let mut grants = self.0.lock().unwrap_or_else(|e| e.into_inner());
        grants.retain(|_, g| g.last.elapsed() < IDLE);
        grants
    }
}
/// Below the transcoder's folder, which is emptied when the server starts:
/// a killed server leaves nothing behind.
fn scratch(state: &AppState) -> PathBuf {
    state.paths.root().join("cache").join("transcode")
}
fn missing() -> ApiError {
    ApiError::NotFound("Cast stream unavailable".into())
}

pub(super) async fn open(
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(target): Json<Target>,
) -> ApiResult<Json<serde_json::Value>> {
    open_library(&state, s, id, target, None).await
}

async fn open_library(
    state: &Shared,
    s: Session,
    id: i64,
    mut target: Target,
    language: Option<String>,
) -> ApiResult<Json<serde_json::Value>> {
    validate(&target)?;
    let (file, path) = s.db.playable_file(id).await?;
    if !Path::new(&path).is_absolute()
        || kinora_core::remote::is_remote(&path)
        || !tokio::fs::metadata(&path).await.is_ok_and(|f| f.is_file())
    {
        return Err(missing());
    }
    let detail = s.db.item_detail(id).await?;
    let info = detail
        .files
        .iter()
        .find(|f| f.file.id == file)
        .ok_or_else(missing)?;
    if let Some(ms) = info.file.duration_ms.filter(|ms| *ms > 0) {
        target.duration_ms = ms as u64;
    }
    if !(1..=86400000).contains(&target.duration_ms) {
        return Err(missing());
    }
    for (index, kind) in [(target.audio, "audio"), (target.subtitle, "subtitle")] {
        if let Some(i) = index
            && !info
                .streams
                .iter()
                .any(|st| st.kind == kind && st.stream_index as u32 == i)
        {
            return Err(ApiError::Invalid("track unavailable".into()));
        }
    }
    // The library has authoritative codec metadata. Also handle a new
    // episode where the same language changes from text to pictures.
    if let Some(codec) = target.subtitle.and_then(|index| {
        info.streams
            .iter()
            .find(|st| st.kind == "subtitle" && st.stream_index as u32 == index)
            .and_then(|st| st.codec.as_deref())
    }) {
        target.burn_in = kinora_cast::bitmap_subtitle(codec);
    }
    let height = state.max_transcode_height.unwrap_or(1080).min(1080).min(
        info.file
            .height
            .and_then(|h| u32::try_from(h).ok())
            .filter(|h| *h > 0)
            .unwrap_or(1080),
    );
    register(
        state,
        s,
        target,
        Input::Library { item: id, file },
        height,
        language,
        None,
    )
}

fn validate(target: &Target) -> ApiResult<()> {
    let ip = target.receiver;
    if !(ip.is_private() || ip.is_link_local() || ip.is_loopback())
        || target.burn_in
            && (target.subtitle.is_none()
                || target.external.is_some()
                || target.delay_ms.unsigned_abs() > 10000)
        || target.delay_ms.unsigned_abs() > 600000
        || target.audio_delay_ms.unsigned_abs() > 10000
        || target
            .audio
            .into_iter()
            .chain(target.subtitle)
            .any(|i| i > 1024)
    {
        return Err(ApiError::Invalid("invalid receiver or track".into()));
    }
    Ok(())
}

// The server speaks HTTP. Only an HTTPS terminator on this machine
// may assert that the client connection was protected.
fn require_tls(
    source: &StreamSource,
    peer: SocketAddr,
    headers: &axum::http::HeaderMap,
) -> ApiResult<()> {
    if matches!(source, StreamSource::Rd { .. })
        && !(peer.ip().to_canonical().is_loopback()
            && headers
                .get("x-forwarded-proto")
                .is_some_and(|p| p == "https"))
    {
        return Err(ApiError::Forbidden(
            "RD+ requires a local HTTPS reverse proxy",
        ));
    }
    Ok(())
}

pub(super) async fn open_stream(
    State(state): State<Shared>,
    s: Session,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    Json(req): Json<StreamRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    require_tls(&req.source, peer, &headers)?;
    prepare_stream(&state, s, req).await
}

async fn prepare_stream(
    state: &Shared,
    s: Session,
    req: StreamRequest,
) -> ApiResult<Json<serde_json::Value>> {
    validate(&req.target)?;
    let duration = req.target.duration_ms;
    if !(1..=86400000).contains(&duration)
        || req.position_ms > duration
        || !(2..=16384).contains(&req.height)
    {
        return Err(ApiError::Invalid("invalid stream timeline".into()));
    }
    drop(state.casts.lock()); // Reap idle readers before taking a slot.
    // Give a just-replaced grant time to process DELETE, even on a
    // server configured for a single encoder.
    let permit = tokio::time::timeout(
        Duration::from_secs(1),
        state.stream_slots.clone().acquire_owned(),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or_else(|| ApiError::Busy("Too many active streams".into()))?;
    let cache = scratch(state).join("torrent");
    let input = tokio::time::timeout(Duration::from_secs(12), async {
        match req.source {
            StreamSource::PreparedRd(stream) => Ok(Input::Rd(stream)),
            StreamSource::Rd {
                link,
                identity,
                renew,
            } => DebridStream::cast(&link, identity.as_ref(), renew)
                .await
                .map(Input::Rd)
                .map_err(|_| missing()),
            StreamSource::Torrent { torrent } => {
                if !state.torrent_cast {
                    return Err(ApiError::Forbidden("Torrent casting disabled on server"));
                }
                torrent
                    .open(&cache, Some((req.position_ms as i64, duration as i64)))
                    .await
                    .map(Input::Torrent)
                    .map_err(|_| missing())
            }
        }
    })
    .await
    .map_err(|_| missing())??;
    if s.db.session_user(&s.token_hash).await?.is_none() {
        return Err(missing());
    }
    let height = state
        .max_transcode_height
        .unwrap_or(1080)
        .min(1080)
        .min(req.height)
        & !1;
    let language = (req.target.subtitle.is_some() || req.target.external.is_some()).then(|| {
        req.language
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 24
                    && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            .unwrap_or_else(|| "und".into())
    });
    register(state, s, req.target, input, height, language, Some(permit))
}

fn register(
    state: &Shared,
    s: Session,
    target: Target,
    input: Input,
    height: u32,
    language: Option<String>,
    permit: Option<tokio::sync::OwnedSemaphorePermit>,
) -> ApiResult<Json<serde_json::Value>> {
    validate(&target)?;
    let language = language.filter(|_| !target.burn_in);
    let ip = target.receiver;
    let key = auth::new_token();
    let mut grants = state.casts.lock();
    grants.retain(|_, g| g.owner != s.token_hash || g.target.receiver != ip);
    if grants.len() >= 128 || grants.values().filter(|g| g.owner == s.token_hash).count() >= 3 {
        return Err(ApiError::Busy("Too many Cast sessions".into()));
    }
    let hash = auth::token_hash(&key);
    if permit.is_some() {
        // A killed sender cannot send DELETE. Retire readers even if the
        // receiver never makes another request, including after logout.
        let weak = Arc::downgrade(state);
        let owner = s.token_hash.clone();
        let id = hash.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                let Some(state) = weak.upgrade() else {
                    break;
                };
                if !state.casts.lock().contains_key(&id) {
                    break;
                }
                if !matches!(state.db.session_user(&owner).await, Ok(Some(_))) {
                    state.casts.lock().remove(&id);
                    break;
                }
            }
        });
    }
    grants.insert(
        hash,
        Grant {
            target,
            owner: s.token_hash,
            input: Arc::new(input),
            language,
            _permit: permit.map(Arc::new),
            height,
            last: Instant::now(),
            slot: Default::default(),
            encoder: Default::default(),
        },
    );
    Ok(Json(json!({"key":key})))
}

pub(super) async fn close(
    State(state): State<Shared>,
    s: Session,
    UrlPath(key): UrlPath<String>,
) -> ApiResult<Json<bool>> {
    let mut grants = state.casts.lock();
    let key = auth::token_hash(&key);
    if grants.get(&key).is_none_or(|g| g.owner != s.token_hash) {
        return Err(missing());
    }
    grants.remove(&key);
    Ok(Json(true))
}

fn cors() -> [(&'static str, &'static str); 5] {
    [
        ("access-control-allow-origin", "*"),
        ("access-control-allow-methods", "GET, HEAD, OPTIONS"),
        (
            "access-control-allow-headers",
            "Range, Content-Type, Accept, Origin",
        ),
        ("access-control-allow-private-network", "true"),
        (
            "access-control-expose-headers",
            "Content-Length, Content-Range, Accept-Ranges",
        ),
    ]
}
pub(super) async fn options() -> impl IntoResponse {
    (StatusCode::NO_CONTENT, cors())
}

fn playlist(ms: u64, quality: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n",
    );
    for i in 0..ms.div_ceil(PART) {
        let length = (ms - i * PART).min(PART) as f64 / 1000.;
        let ext = if quality == "text" { "vtt" } else { "ts" };
        writeln!(out, "#EXTINF:{length:.3},\n{quality}-{i}.{ext}").unwrap();
    }
    out.push_str("#EXT-X-ENDLIST\n");
    out
}

pub(super) async fn media(
    State(state): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    UrlPath((key, name)): UrlPath<(String, String)>,
) -> ApiResult<Response> {
    let hash = auth::token_hash(&key);
    let g = {
        let mut grants = state.casts.lock();
        let g = grants
            .get_mut(&hash)
            .filter(|g| IpAddr::V4(g.target.receiver) == peer.ip().to_canonical())
            .ok_or_else(missing)?;
        g.last = Instant::now();
        g.clone()
    };
    let user = state.db.session_user(&g.owner).await?.ok_or_else(missing)?;
    let (path, protocols) = match &*g.input {
        Input::Library { item, file } => {
            let (current, path) = state.db.for_user(user.id).playable_file(*item).await?;
            if current != *file
                || !Path::new(&path).is_absolute()
                || kinora_core::remote::is_remote(&path)
            {
                return Err(missing());
            }
            (path, "file")
        }
        // Only URLs minted by our own range readers may reach FFmpeg.
        #[cfg(test)]
        Input::TestReader(url) => (url.clone(), "http,tcp"),
        Input::Rd(stream) => (stream.url().to_owned(), "http,tcp"),
        Input::Torrent(stream) => (stream.url().to_owned(), "http,tcp"),
    };
    let response = render(&state, &g, user.id, (&path, protocols), name, || {
        state.casts.lock().contains_key(&hash)
    })
    .await?;
    Ok((cors(), response).into_response())
}

// Authorization stays at the two front doors. Only the Cast receiver gets
// cross-origin access. Recheck the grant and the login around expensive work.
async fn render(
    state: &Shared,
    g: &Grant,
    user_id: i64,
    (path, protocols): (&str, &str),
    name: String,
    active: impl Fn() -> bool,
) -> ApiResult<Response> {
    let data = |mime, bytes: Vec<u8>| ([(header::CONTENT_TYPE, mime)], bytes).into_response();
    let ms = g.target.duration_ms;
    match name.as_str() {
        "master.m3u8" => {
            let mut list = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-INDEPENDENT-SEGMENTS\n");
            let subtitles = if let Some(language) = &g.language {
                list.push_str(&format!("#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"{language}\",LANGUAGE=\"{language}\",DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"text.m3u8\"\n"));
                ",SUBTITLES=\"subs\""
            } else {
                ""
            };
            for (quality, rate) in [("low", 1500000), ("high", 6000000)] {
                list.push_str(&format!(
                    "#EXT-X-STREAM-INF:BANDWIDTH={rate}{subtitles}\n{quality}.m3u8\n"
                ));
            }
            return Ok(data(HLS, list.into_bytes()));
        }
        "low.m3u8" | "high.m3u8" => {
            return Ok(data(
                HLS,
                playlist(ms, name.trim_end_matches(".m3u8")).into_bytes(),
            ));
        }
        "text.m3u8" if g.language.is_some() => {
            return Ok(data(HLS, playlist(ms, "text").into_bytes()));
        }
        _ => {}
    }
    let text_part = if g.language.is_some() {
        name.strip_prefix("text-")
            .and_then(|n| n.strip_suffix(".vtt"))
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| *n < ms.div_ceil(PART))
    } else {
        None
    };
    let captions = name == "captions.vtt"
        && !g.target.burn_in
        && g.target.subtitle.is_some()
        && g.language.is_none();
    let browser_text = web::window_start(&g.target, &name);
    let window = text_part.map(|index| index * PART).or(browser_text);
    let mut command = tokio::process::Command::new(state.transcoder.ffmpeg());
    command.args([
        if window.is_some() {
            "-stdin"
        } else {
            "-nostdin"
        },
        "-v",
        if window.is_some() { "quiet" } else { "error" },
        "-protocol_whitelist",
        protocols,
        "-format_whitelist",
        "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpegts,mpeg,flv,ogg,asf",
    ]);
    let mut stop_ms = None;
    if let Some(window_ms) = window {
        if let Some(index) = text_part
            && let Some(cues) = &g.target.external
        {
            let bytes = text_segment(index, g.target.delay_ms, cues);
            return Ok(([(header::CONTENT_TYPE, "text/vtt")], bytes).into_response());
        }
        // Include eight seconds of overlap and two seconds of video
        // past the window to flush reordered packets. Limit read-ahead
        // between clock checks, including on very fast local connections.
        let first = window_ms as i64 - g.target.delay_ms;
        let end = first + (TEXT_PARTS * PART) as i64;
        if end <= 0 || first >= ms as i64 {
            return Ok(data("text/vtt", b"WEBVTT\n\n".to_vec()));
        }
        stop_ms = Some(end + 2000);
        let start = (first - 8000).max(0);
        command.args([
            "-copyts",
            "-ss",
            &format!("{:.3}", start as f64 / 1000.),
            "-readrate",
            "60",
            "-i",
            path,
        ]);
        text_outputs(&mut command, g.target.subtitle.unwrap());
    } else if captions {
        command.args([
            "-copyts",
            "-itsoffset",
            &format!("{:.3}", g.target.delay_ms as f64 / 1000.),
            "-i",
            path,
            "-ss",
            "0",
            "-map",
            &format!("0:{}", g.target.subtitle.unwrap()),
            "-c:s",
            "webvtt",
            "-f",
            "webvtt",
            "pipe:1",
        ]);
    } else {
        let (quality, index) = name
            .strip_suffix(".ts")
            .and_then(|n| n.split_once('-'))
            .ok_or_else(missing)?;
        let index = index
            .parse::<u64>()
            .ok()
            .filter(|n| *n < ms.div_ceil(PART))
            .ok_or_else(missing)?;
        let (height, rate) = match quality {
            "low" => (480, 1000),
            "high" => (1080, 4500),
            _ => return Err(missing()),
        };
        let start = format!("{:.3}", (index * PART) as f64 / 1000.);
        let encoder = state.transcoder.encoder();
        command.args(encoder.input_args());
        // Delay relative to the movie timeline, not to the start of
        // every segment. Include the tail of the previous segment so
        // positive delays don't insert a new gap every four seconds.
        let delay = g.target.audio_delay_ms;
        // A bitmap can start in a previous part and remain visible after a
        // seek. Decode a bounded overlap, then trim both tracks together.
        let picture = g
            .target
            .subtitle
            .filter(|_| g.target.burn_in)
            .map(|i| (i, g.target.delay_ms));
        let overlap = picture.map_or(0, |(_, ms)| 8000 + ms.max(0) as u64);
        let before = (index * PART).min(overlap.max(delay.max(0) as u64));
        command.args([
            "-ss",
            &format!("{:.3}", (index * PART - before) as f64 / 1000.),
            "-i",
            path,
        ]);
        if before > 0 {
            command.args(["-ss", &format!("{:.3}", before as f64 / 1000.)]);
        }
        if delay > 0 {
            command.args(["-af", &format!("adelay={delay}:all=1")]);
        } else if delay < 0 {
            command.args([
                "-af",
                &format!(
                    "atrim=start={:.3},asetpts=PTS-STARTPTS,apad",
                    -delay as f64 / 1000.
                ),
            ]);
        }
        let part_seconds = PART as f64 / 1000.;
        command.args([
            "-t",
            &part_seconds.to_string(),
            "-map",
            if picture.is_some() {
                "[picture]"
            } else {
                "0:v:0"
            },
            "-map",
            &g.target
                .audio
                .map_or_else(|| "0:a:0?".to_string(), |i| format!("0:{i}")),
            "-sn",
            "-dn",
        ]);
        command.args(encoder.video_with_subtitles(Some(height.min(g.height)), Some(rate), picture));
        // Each TS part has its own encoder. B-frame reordering used to put
        // part 1's first DTS *before* part 0's final DTS. AAC likewise adds
        // one priming packet per new encoder. FFmpeg 6 can also flush an
        // extra AAC packet beyond -t when resampling 44.1 kHz to 48 kHz.
        // Filter on the local packet clock before the muxer adds the
        // segment offset. Keep the last packet starting inside this part.
        command.args([
            "-bf",
            "0",
            "-c:a",
            "aac",
            "-ar",
            "48000",
            "-bsf:a",
            &format!("noise=drop='eq(n,0)+gte(pts*tb,{part_seconds})'"),
            "-ac",
            "2",
            "-b:a",
            "128k",
            "-muxdelay",
            "0",
            "-muxpreload",
            "0",
            "-output_ts_offset",
            &start,
            "-f",
            "mpegts",
            "pipe:1",
        ]);
    }
    let mut recent = g.slot.lock().await;
    if !active() || state.db.session_user(&g.owner).await?.is_none() {
        return Err(missing());
    }
    let mime = if window.is_some() || captions {
        "text/vtt"
    } else {
        "video/mp2t"
    };
    if let Some((_, bytes)) = recent.parts.iter().find(|(file, _)| file == &name) {
        return Ok(([(header::CONTENT_TYPE, mime)], bytes.clone()).into_response());
    }
    if let Some(index) = text_part
        && let Some((first, output)) = &recent.text
        && (*first..*first + TEXT_PARTS).contains(&index)
    {
        let bytes = text_segment(index, g.target.delay_ms, output);
        return Ok(([(header::CONTENT_TYPE, mime)], bytes).into_response());
    }
    let slot = state.transcoder.reserve_cast(user_id);
    let video = !captions && window.is_none();
    if video {
        let mut status = g.encoder.lock();
        status.busy = slot.is_none();
        status.failed = false;
    }
    let _slot = slot.ok_or_else(|| ApiError::Busy("Encoder busy".into()))?;
    let started = Instant::now();
    let result =
        tokio::time::timeout(Duration::from_secs(20), encode_part(&mut command, stop_ms)).await;
    if video {
        let mut status = g.encoder.lock();
        status.failed = !matches!(&result, Ok(Ok(_)));
        if !status.failed {
            status
                .first_ms
                .get_or_insert(started.elapsed().as_millis() as u64);
        }
    }
    let output = result
        .map_err(|_| ApiError::Busy("Encoder timeout".into()))?
        .map_err(|_| missing())?;
    if !active() || state.db.session_user(&g.owner).await?.is_none() {
        return Err(missing());
    }
    let bytes = if let Some(start_ms) = browser_text {
        web::captions(start_ms, &output)
    } else if let Some(index) = text_part {
        let bytes = text_segment(index, g.target.delay_ms, &output);
        if output.len() <= 256 * 1024 {
            recent.text = Some((index, output));
        }
        bytes
    } else {
        axum::body::Bytes::from(output)
    };
    if !captions {
        recent.remember(name, bytes.clone());
    }
    Ok(([(header::CONTENT_TYPE, mime)], bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn clock_requires_a_real_packet_past_the_window() {
        let mut log = &b"#tb 0: 1/90000\n0, 0, 89999, 1, 0\n0, 90000, N/A, 1, 0\n"[..];
        assert!(!reached_window(&mut log, 1000).await.unwrap());
        let mut log = &b"#tb 0: 1/90000\n0, 0, 90000, 1, 0\n"[..];
        assert!(reached_window(&mut log, 1000).await.unwrap());
    }

    #[tokio::test]
    async fn unresponsive_quit_does_not_read_to_the_last_sparse_cue() {
        // -nostdin deterministically models a lost quit. Without a stop
        // after the window the second cue would take 10 seconds to arrive.
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("gap.srt");
        std::fs::write(&text,"1\n00:00:00,100 --> 00:00:01,000\nOpening\n\n2\n00:03:20,000 --> 00:03:21,000\nLate\n\n").unwrap();
        let path = dir.path().join("gap.mkv");
        let Ok(ok) = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=size=32x32:rate=5:duration=210",
                "-i",
            ])
            .arg(text)
            .args(["-c:v", "mpeg4", "-c:s", "srt"])
            .arg(&path)
            .status()
        else {
            eprintln!("FFmpeg missing");
            return;
        };
        assert!(ok.success());
        let mut command = tokio::process::Command::new("ffmpeg");
        command
            .args(["-nostdin", "-v", "quiet", "-readrate", "20", "-i"])
            .arg(path);
        text_outputs(&mut command, 1);
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            encode_part(&mut command, Some(3000)),
        )
        .await
        .expect("waited for the end of the movie");
        let cue = String::from_utf8(result.unwrap()).unwrap();
        assert!(cue.contains("Opening") && !cue.contains("Late"), "{cue}");
    }

    #[tokio::test]
    async fn seekable_reader_cast_keeps_clock_audio_and_overlapping_text() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path().join("data"));
        paths.ensure().unwrap();
        let db = Database::open_in_memory().await.unwrap();
        let user = db.create_user("test", "unused", false).await.unwrap();
        let owner = auth::token_hash(&auth::new_token());
        db.create_session(user.id, &owner, None, 3600)
            .await
            .unwrap();
        let session_user_id = user.id;
        let session = Session {
            db: db.for_user(user.id),
            user,
            token_hash: owner.clone(),
        };
        let state = Arc::new(AppState::new(db, paths, 1));
        let path = dir.path().join("video.mkv");
        let text = dir.path().join("text.srt");
        std::fs::write(&text,"1\n00:00:01,000 --> 00:00:03,000\nOpening\n\n2\n00:00:14,000 --> 00:00:17,000\nSwedish cue\n\n").unwrap();
        let Ok(ok) = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=24:duration=30",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=30",
                "-i",
            ])
            .arg(text)
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-g",
                "48",
                "-c:a",
                "aac",
                "-c:s",
                "srt",
            ])
            .arg(&path)
            .status()
        else {
            eprintln!("FFmpeg missing");
            return;
        };
        assert!(ok.success());
        let reader = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/private.bin", reader.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(
                reader,
                Router::new().route_service("/private.bin", ServeFile::new(path)),
            )
            .await
            .unwrap();
        });
        let target = Target {
            receiver: Ipv4Addr::LOCALHOST,
            duration_ms: 30000,
            audio: Some(1),
            subtitle: Some(2),
            burn_in: false,
            delay_ms: 500,
            audio_delay_ms: 0,
            external: None,
        };
        let grant = register(
            &state,
            session,
            target,
            Input::TestReader(url),
            180,
            Some("sv".into()),
            Some(state.stream_slots.clone().try_acquire_owned().unwrap()),
        )
        .unwrap();
        let key = grant.0["key"].as_str().unwrap();
        let get = async |name: &str| {
            let response = media(
                State(state.clone()),
                ConnectInfo("127.0.0.1:1234".parse().unwrap()),
                UrlPath((key.to_owned(), name.to_owned())),
            )
            .await
            .unwrap();
            axum::body::to_bytes(response.into_body(), 12 * 1024 * 1024)
                .await
                .unwrap()
        };
        let list = String::from_utf8(get("master.m3u8").await.to_vec()).unwrap();
        assert!(list.contains("LANGUAGE=\"sv\"") && !list.contains("private.bin"));
        assert_eq!(list.matches("SUBTITLES=\"subs\"").count(), 2);
        let captions = String::from_utf8(get("text.m3u8").await.to_vec()).unwrap();
        assert!(captions.contains("text-4.vtt"));
        for part in ["text-4.vtt", "text-3.vtt"] {
            let cue = String::from_utf8(get(part).await.to_vec()).unwrap();
            assert!(
                cue.contains("00:00:14.5")
                    && cue.contains("Swedish cue")
                    && !cue.contains("Opening"),
                "{cue}"
            );
        }
        let busy = state.transcoder.reserve_cast(session_user_id).unwrap();
        let empty = String::from_utf8(get("text-6.vtt").await.to_vec()).unwrap();
        let encoder = state.casts.lock()[&auth::token_hash(key)].encoder.clone();
        let response = media(
            State(state.clone()),
            ConnectInfo("127.0.0.1:1234".parse().unwrap()),
            UrlPath((key.to_owned(), "low-4.ts".to_owned())),
        )
        .await;
        assert!(matches!(response, Err(ApiError::Busy(_))));
        assert_eq!(json!(encoder)["busy"], true);
        assert!(json!(encoder)["firstMs"].is_null());
        drop(busy);
        assert!(empty.starts_with("WEBVTT") && !empty.contains("-->"));
        let ts = dir.path().join("check.ts");
        std::fs::write(&ts, get("low-4.ts").await).unwrap();
        assert_eq!(json!(encoder)["busy"], false);
        assert!(json!(encoder)["firstMs"].is_number());
        // An identical retry must work even when no encoder slot is free.
        {
            let _busy = state.transcoder.reserve_cast(session_user_id).unwrap();
            assert_eq!(get("low-4.ts").await.as_ref(), std::fs::read(&ts).unwrap());
        }
        let result = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,start_time",
                "-of",
                "json",
            ])
            .arg(ts)
            .output()
            .unwrap();
        let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(data["streams"][0]["codec_name"], "h264");
        assert_eq!(data["streams"][1]["codec_name"], "aac");
        for track in data["streams"].as_array().unwrap() {
            assert!(
                (track["start_time"]
                    .as_str()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap()
                    - 16.)
                    .abs()
                    < 0.2
            );
        }
        state.db.delete_session(&owner).await.unwrap();
        assert!(
            media(
                State(state.clone()),
                ConnectInfo("127.0.0.1:1234".parse().unwrap()),
                UrlPath((key.to_owned(), "low-4.ts".into()))
            )
            .await
            .is_err()
        );
    }

    use std::sync::atomic::{AtomicU64, Ordering};
    struct Metered {
        body: axum::body::Body,
        bytes: Arc<AtomicU64>,
        slow: bool,
        delay: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
    }

    impl hyper::body::Body for Metered {
        type Data = axum::body::Bytes;
        type Error = axum::Error;
        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
            if let Some(wait) = &mut self.delay {
                std::task::ready!(wait.as_mut().poll(cx));
                self.delay = None;
            }
            let frame = std::pin::Pin::new(&mut self.body).poll_frame(cx);
            if let std::task::Poll::Ready(Some(Ok(part))) = &frame
                && let Some(data) = part.data_ref()
            {
                self.bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
                if self.slow {
                    // Bound the share to about 4 MiB/s. A full pass over the
                    // hour-long fixture cannot finish within the encoder limit.
                    let delay = Duration::from_secs_f64(data.len() as f64 / 4194304.);
                    self.delay = Some(Box::pin(tokio::time::sleep(delay)));
                }
            }
            frame
        }
    }

    async fn metered_movie(
        dir: &tempfile::TempDir,
        slow: bool,
    ) -> (Shared, Session, Target, String, Arc<AtomicU64>) {
        let path = std::env::var("KINORA_CAST_CLOCK").unwrap();
        let paths = AppPaths::at(dir.path().join("data"));
        paths.ensure().unwrap();
        let db = Database::open_in_memory().await.unwrap();
        let user = db.create_user("test", "unused", false).await.unwrap();
        let owner = auth::token_hash(&auth::new_token());
        db.create_session(user.id, &owner, None, 7200)
            .await
            .unwrap();
        let session = Session {
            db: db.for_user(user.id),
            user,
            token_hash: owner,
        };
        let state = Arc::new(AppState::new(db, paths, 1));
        let reader = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/private.bin", reader.local_addr().unwrap());
        let bytes = Arc::new(AtomicU64::default());
        let counter = bytes.clone();
        let meter = axum::middleware::map_response(move |response: axum::response::Response| {
            let counter = counter.clone();
            async move {
                response.map(|body| {
                    axum::body::Body::new(Metered {
                        body,
                        bytes: counter,
                        slow,
                        delay: None,
                    })
                })
            }
        });
        tokio::spawn(async move {
            axum::serve(
                reader,
                Router::new()
                    .route_service("/private.bin", ServeFile::new(path))
                    .layer(meter),
            )
            .await
            .unwrap();
        });
        let target = Target {
            receiver: Ipv4Addr::LOCALHOST,
            duration_ms: 3600000,
            audio: Some(4),
            subtitle: Some(2),
            burn_in: false,
            delay_ms: 0,
            audio_delay_ms: 0,
            external: None,
        };
        (state, session, target, url, bytes)
    }

    #[tokio::test]
    #[ignore = "generated 720p clock over a throttled local share"]
    async fn browser_captions_at_29_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let (state, session, mut target, url, bytes) = metered_movie(&dir, true).await;
        target.receiver = Ipv4Addr::UNSPECIFIED;
        let grant = Grant {
            target,
            owner: session.token_hash,
            input: Arc::new(Input::TestReader(url.clone())),
            language: None,
            _permit: None,
            height: 720,
            last: Instant::now(),
            slot: Default::default(),
            encoder: Default::default(),
        };
        let before = Instant::now();
        let response = render(
            &state,
            &grant,
            session.user.id,
            (&url, "http,tcp"),
            "captions-108.vtt".to_owned(),
            || true,
        )
        .await
        .unwrap();
        let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        assert!(
            text.contains("Svenska 29:00") && !text.contains("Svenska 00:00"),
            "{text}"
        );
        let read = bytes.load(Ordering::Relaxed);
        eprintln!(
            "29:00 web subtitle input: {read} bytes in {:?}",
            before.elapsed()
        );
        assert!(read < 32 * 1024 * 1024);
    }

    #[tokio::test]
    #[ignore = "requires KINORA_CAST_CLOCK"]
    async fn server_scene_matrix() {
        let dir = tempfile::tempdir().unwrap();
        let (state, session, target, url, _) = metered_movie(&dir, false).await;
        let grant = register(
            &state,
            session,
            target,
            Input::TestReader(url),
            720,
            Some("sv".into()),
            None,
        )
        .unwrap();
        let key = grant.0["key"].as_str().unwrap();
        let get = async |name: String| {
            let response = media(
                State(state.clone()),
                ConnectInfo("127.0.0.1:1234".parse().unwrap()),
                UrlPath((key.to_owned(), name)),
            )
            .await
            .unwrap();
            axum::body::to_bytes(response.into_body(), 12 * 1024 * 1024)
                .await
                .unwrap()
        };
        for (index, expected) in [(0, 96u8), (180, 160), (435, 255)] {
            let cue = get(format!("text-{index}.vtt")).await;
            assert!(
                String::from_utf8_lossy(&cue).contains(&format!("Svenska {:02}:00", index / 15))
            );
            for quality in ["high", "low"] {
                let video = get(format!("{quality}-{index}.ts")).await;
                let path = dir.path().join("first.ts");
                std::fs::write(&path, video).unwrap();
                // Scale the crop to the same coordinates for both variants.
                let frame = tokio::process::Command::new(state.transcoder.ffmpeg())
                    .args(["-nostdin", "-v", "error", "-i"])
                    .arg(path)
                    .args([
                        "-frames:v",
                        "1",
                        "-vf",
                        "scale=1280:720,crop=16:16:16:24",
                        "-pix_fmt",
                        "gray",
                        "-f",
                        "rawvideo",
                        "-",
                    ])
                    .output()
                    .await
                    .unwrap();
                assert!(
                    frame.status.success()
                        && frame.stdout.len() == 256
                        && frame.stdout.iter().all(|v| v.abs_diff(expected) <= 12),
                    "wrong first picture for {quality} at {index}: {:?}",
                    frame.stdout.first()
                );
            }
        }
    }

    #[tokio::test]
    #[ignore = "900 FFmpeg segments with the generated 720p clock"]
    async fn server_episode() {
        let dir = tempfile::tempdir().unwrap();
        let (state, session, target, url, bytes) = metered_movie(&dir, false).await;
        let grant = register(
            &state,
            session,
            target,
            Input::TestReader(url),
            720,
            Some("sv".into()),
            None,
        )
        .unwrap();
        let key = grant.0["key"].as_str().unwrap();
        let get = async |name: &str| {
            let response = media(
                State(state.clone()),
                ConnectInfo("127.0.0.1:1234".parse().unwrap()),
                UrlPath((key.to_owned(), name.to_owned())),
            )
            .await
            .unwrap();
            axum::body::to_bytes(response.into_body(), 12 * 1024 * 1024)
                .await
                .unwrap()
        };
        let sv = String::from_utf8(get("text-435.vtt").await.to_vec()).unwrap();
        assert!(sv.contains("Svenska 29:00"));
        let read = bytes.swap(0, Ordering::Relaxed);
        eprintln!("29:00 sparse subtitle input: {read} bytes");
        assert!(read < 32 * 1024 * 1024, "read past subtitle window");
        let master = String::from_utf8(get("master.m3u8").await.to_vec()).unwrap();
        let rates: Vec<_> = master
            .lines()
            .filter_map(|line| line.split_once("BANDWIDTH="))
            .map(|(_, v)| v.split(',').next().unwrap().parse::<u64>().unwrap())
            .collect();
        let mut reserve = 0.0_f64;
        let mut stalls = 0.0_f64;
        let mut switches = 0;
        let mut last = "";
        let mut slowest_av = (Duration::ZERO, 0);
        let mut slowest_text = (Duration::ZERO, 0);
        let mut checkpoint = None;
        for i in 0..900 {
            let capacity = if (60..90).contains(&(i % 150)) {
                2_000_000
            } else {
                10_000_000
            };
            let quality = if rates[1] <= capacity * 8 / 10 {
                "high"
            } else {
                "low"
            };
            assert!(rates[0] <= capacity * 8 / 10);
            if i > 0 && quality != last {
                switches += 1;
            }
            last = quality;
            let file = format!("{quality}-{i}.ts");
            let before = Instant::now();
            let video = get(&file).await;
            let av_time = before.elapsed();
            slowest_av = slowest_av.max((av_time, i));
            assert!(video.len() > 188 && video.chunks(188).all(|p| p[0] == 0x47));
            let text_started = Instant::now();
            let cue = String::from_utf8(get(&format!("text-{i}.vtt")).await.to_vec()).unwrap();
            let text_time = text_started.elapsed();
            slowest_text = slowest_text.max((text_time, i));
            if i == 632 {
                eprintln!("42:08 · AV {av_time:?}, text {text_time:?}");
                checkpoint = Some(video.clone());
            }
            assert!(cue.starts_with("WEBVTT") && !cue.contains("English"));
            if [0, 180, 225, 435, 480].contains(&i) {
                assert!(
                    cue.contains(&format!("Svenska {:02}:00", i / 15)),
                    "part {i}: {cue}"
                );
            }
            let mut elapsed = before.elapsed().as_secs_f64()
                + 8. * (video.len() + cue.len()) as f64 / capacity as f64;
            if matches!(i, 15 | 435 | 632) {
                // Model five seconds offline and an identical retry. No
                // wall time is spent on the viewer's two-minute pause.
                assert_eq!(get(&file).await, video);
                elapsed += 5.;
            }
            if i > 0 {
                stalls += (elapsed - reserve).max(0.);
            }
            reserve = ((reserve - elapsed).max(0.) + 4.).min(24.);
            if i % 100 == 0 {
                eprintln!("part {i}, buffer {reserve:.1}, simulated stalls {stalls:.2}s");
            }
        }
        eprintln!(
            "Slowest muxed video/audio: {slowest_av:?}, subtitles: {slowest_text:?} (time, part)"
        );
        eprintln!("900 parts, {switches} switches, simulated stalls {stalls:.2}s");
        eprintln!("total input: {} bytes", bytes.load(Ordering::Relaxed));
        assert_eq!(switches, 12);
        assert!(stalls < 10.);
        // The server produces one MPEG-TS containing both streams. Time
        // each decoder independently on that exact part after the run,
        // so neither measurement can cost the simulated viewer buffer.
        let sample = dir.path().join("checkpoint.ts");
        std::fs::write(&sample, checkpoint.unwrap()).unwrap();
        for track in ["0:v:0", "0:a:0"] {
            let start = Instant::now();
            let frames = tokio::process::Command::new(state.transcoder.ffmpeg())
                .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                .arg(&sample)
                .args(["-map", track, "-f", "framecrc", "-"])
                .output()
                .await
                .unwrap();
            let elapsed = start.elapsed();
            assert!(
                frames.status.success(),
                "{}",
                String::from_utf8_lossy(&frames.stderr)
            );
            let count = frames
                .stdout
                .split(|b| *b == b'\n')
                .filter(|line| line.starts_with(b"0,"))
                .count();
            assert!(count > 0, "missing decoded {track}");
            eprintln!("42:08 · decode {track} in {elapsed:?} ({count} frames)");
        }
    }
}
