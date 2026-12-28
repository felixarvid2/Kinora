//! Receiver-only HLS. The paired client chooses an item, never a path.
//! Encode only requested intervals, so seeking to 29:00 costs one segment.
use super::*;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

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
    delay_ms: i64,
}
#[derive(Clone)]
struct Grant {
    target: Target,
    owner: Vec<u8>,
    item: i64,
    file: i64,
    height: u32,
    last: Instant,
    // Limit a receiver to one encoding at a time, even on parallel fetches.
    slot: Arc<tokio::sync::Mutex<()>>,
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
fn missing() -> ApiError {
    ApiError::NotFound("Cast stream unavailable".into())
}

pub(super) async fn open(
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<i64>,
    Json(mut target): Json<Target>,
) -> ApiResult<Json<serde_json::Value>> {
    let ip = target.receiver;
    if !(ip.is_private() || ip.is_link_local() || ip.is_loopback())
        || target.delay_ms.unsigned_abs() > 600000
    {
        return Err(ApiError::Invalid(
            "invalid receiver or subtitle delay".into(),
        ));
    }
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
    let height = state.max_transcode_height.unwrap_or(1080).min(1080).min(
        info.file
            .height
            .and_then(|h| u32::try_from(h).ok())
            .filter(|h| *h > 0)
            .unwrap_or(1080),
    );
    let key = auth::new_token();
    let mut grants = state.casts.lock();
    grants.retain(|_, g| g.owner != s.token_hash || g.target.receiver != ip);
    if grants.len() >= 128 || grants.values().filter(|g| g.owner == s.token_hash).count() >= 3 {
        return Err(ApiError::Busy("Too many Cast sessions".into()));
    }
    grants.insert(
        auth::token_hash(&key),
        Grant {
            target,
            owner: s.token_hash,
            item: id,
            file,
            height,
            last: Instant::now(),
            slot: Default::default(),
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
        writeln!(out, "#EXTINF:{length:.3},\n{quality}-{i}.ts").unwrap();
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
    let (file, path) = state.db.for_user(user.id).playable_file(g.item).await?;
    if file != g.file || !Path::new(&path).is_absolute() || kinora_core::remote::is_remote(&path) {
        return Err(missing());
    }
    let data =
        |mime, bytes: Vec<u8>| (cors(), [(header::CONTENT_TYPE, mime)], bytes).into_response();
    let ms = g.target.duration_ms;
    match name.as_str() {
        "master.m3u8"=>return Ok(data(HLS,b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH=1500000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=6000000\nhigh.m3u8\n".to_vec())),
        "low.m3u8"|"high.m3u8"=>return Ok(data(HLS,playlist(ms,name.trim_end_matches(".m3u8")).into_bytes())),
        _=>{}
    }
    let captions = name == "captions.vtt" && g.target.subtitle.is_some();
    let mut command = tokio::process::Command::new(state.transcoder.ffmpeg());
    command.args([
        "-nostdin",
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpegts,mpeg,flv,ogg,asf",
    ]);
    if captions {
        command.args([
            "-copyts",
            "-itsoffset",
            &format!("{:.3}", g.target.delay_ms as f64 / 1000.),
            "-i",
            &path,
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
        command.args([
            "-ss",
            &start,
            "-i",
            &path,
            "-t",
            "4",
            "-map",
            "0:v:0",
            "-map",
            &g.target
                .audio
                .map_or_else(|| "0:a:0?".to_string(), |i| format!("0:{i}")),
            "-sn",
            "-dn",
        ]);
        command.args(encoder.video_args(Some(height.min(g.height)), Some(rate)));
        command.args([
            "-c:a",
            "aac",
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
    let _guard = g.slot.lock().await;
    if !state.casts.lock().contains_key(&hash) {
        return Err(missing());
    }
    let _slot = state
        .transcoder
        .reserve_cast(user.id)
        .ok_or_else(|| ApiError::Busy("Encoder busy".into()))?;
    let output = tokio::time::timeout(Duration::from_secs(20), async {
        use std::process::Stdio;
        let mut child = command
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| missing())?;
        let mut bytes = Vec::new();
        const MAX: u64 = 12 * 1024 * 1024;
        child
            .stdout
            .take()
            .unwrap()
            .take(MAX + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| missing())?;
        if bytes.is_empty()
            || bytes.len() as u64 > MAX
            || !child.wait().await.is_ok_and(|s| s.success())
        {
            return Err(missing());
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| ApiError::Busy("Encoder timeout".into()))??;
    if !state.casts.lock().contains_key(&hash) || state.db.session_user(&g.owner).await?.is_none() {
        return Err(missing());
    }
    Ok(data(
        if captions { "text/vtt" } else { "video/mp2t" },
        output,
    ))
}
