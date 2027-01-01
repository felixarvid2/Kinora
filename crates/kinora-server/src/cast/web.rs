//! Browser media elements cannot set a bearer header. A signed-in viewer
//! exchanges it for a temporary HttpOnly cookie valid only for one file.
//! The URL contains a public selector, never the secret or sign-in token.
//! Browser grants are separate from device-bound Cast grants and have no CORS.
use super::*;
use axum::http::HeaderMap;

const LIFETIME: Duration = Duration::from_secs(8 * 3600);
const COOKIE: &str = "kinora_play";
const SIDECAR: u32 = 10_000;
const WINDOW_MS: u64 = PART * TEXT_PARTS;

// A single WebVTT file can require reading an entire network share before
// playback starts. Extract just the window at the viewer's playhead. Keep
// the browser's clock in absolute seconds across seeks and track changes.
fn window_size(target: &Target) -> Option<u64> {
    (target.receiver.is_unspecified()
        && target.subtitle.is_some()
        && !target.burn_in
        && target.duration_ms > WINDOW_MS)
        .then_some(WINDOW_MS)
}

pub(super) fn window_start(target: &Target, name: &str) -> Option<u64> {
    let ms = window_size(target)?;
    name.strip_prefix("captions-")?
        .strip_suffix(".vtt")?
        .parse::<u64>()
        .ok()?
        .checked_mul(ms)
        .filter(|start| *start < target.duration_ms)
}

pub(super) fn captions(start_ms: u64, output: &[u8]) -> axum::body::Bytes {
    let mut vtt = String::from("WEBVTT\n\n");
    kinora_media::webvtt::append_cues(
        &mut vtt,
        output,
        0.,
        start_ms as f64 / 1000.,
        (start_ms + WINDOW_MS) as f64 / 1000.,
    );
    vtt.into_bytes().into()
}

#[test]
fn caption_windows_belong_only_to_selected_browser_text_and_stay_inside_the_movie() {
    let mut target = Target {
        receiver: Ipv4Addr::UNSPECIFIED,
        duration_ms: WINDOW_MS * 2 + 1,
        audio: None,
        subtitle: Some(3),
        burn_in: false,
        delay_ms: 0,
        audio_delay_ms: 0,
        external: None,
    };
    assert_eq!(window_start(&target, "captions-2.vtt"), Some(2 * WINDOW_MS));
    for bad in [
        "captions-3.vtt",
        "captions--1.vtt",
        "captions-18446744073709551615.vtt",
        "captions-0.ts",
    ] {
        assert_eq!(window_start(&target, bad), None);
    }
    target.receiver = Ipv4Addr::LOCALHOST;
    assert_eq!(window_size(&target), None);
    target.receiver = Ipv4Addr::UNSPECIFIED;
    target.burn_in = true;
    assert_eq!(window_size(&target), None);
    target.burn_in = false;
    target.subtitle = None;
    assert_eq!(window_size(&target), None);
}

struct Player {
    grant: Grant,
    secret: Vec<u8>,
    mime: &'static str,
    caption: Option<PathBuf>,
}

#[derive(Default)]
pub(crate) struct Browsers(Mutex<HashMap<String, Arc<Player>>>);
impl Browsers {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Player>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn reap(&self) {
        self.lock().retain(|_, p| p.grant.last.elapsed() < LIFETIME);
    }
    pub(crate) fn sign_out(&self, owner: &[u8]) {
        self.lock().retain(|_, p| p.grant.owner != owner);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    audio: Option<u32>,
    subtitle: Option<u32>,
}

fn cookie(play: &str, secret: &str, headers: &HeaderMap) -> HeaderValue {
    let https = headers
        .get(header::ORIGIN)
        .is_some_and(|s| s.as_bytes().starts_with(b"https://"))
        || headers
            .get("x-forwarded-proto")
            .is_some_and(|s| s == "https");
    let secure = if https { "; Secure" } else { "" };
    let ttl = if secret.is_empty() {
        0
    } else {
        LIFETIME.as_secs()
    };
    // Only server-generated base64url values enter this header.
    HeaderValue::from_str(&format!("{COOKIE}={secret}; Path=/web-play/{play}/; Max-Age={ttl}; HttpOnly; SameSite=Strict{secure}")).unwrap()
}

fn same_site(headers: &HeaderMap) -> ApiResult<()> {
    if headers
        .get("sec-fetch-site")
        .is_some_and(|s| s != "same-origin" && s != "none")
    {
        return Err(ApiError::Forbidden("Open the player on this server"));
    }
    Ok(())
}

fn source_type(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

fn describe(track: &kinora_db::StreamRecord) -> serde_json::Value {
    json!({"index":track.stream_index,"codec":track.codec,"language":track.language,
        "title":track.title,"channels":track.channels,"forced":track.is_forced})
}

fn valid_sidecar(path: &str) -> bool {
    Path::new(path).is_absolute()
        && matches!(
            Path::new(path)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "srt" | "vtt" | "ass" | "ssa"
        )
}

pub(crate) async fn open(
    State(state): State<Shared>,
    s: Session,
    UrlPath(id): UrlPath<i64>,
    headers: HeaderMap,
    Json(selection): Json<Selection>,
) -> ApiResult<Response> {
    same_site(&headers)?;
    let (file, path) = s.db.playable_file(id).await?;
    let detail = s.db.item_detail(id).await?;
    let info = detail
        .files
        .iter()
        .find(|f| f.file.id == file)
        .ok_or_else(missing)?;
    if !kinora_core::remote::is_remote(&path)
        && (!Path::new(&path).is_absolute()
            || !tokio::fs::metadata(&path).await.is_ok_and(|f| f.is_file()))
    {
        return Err(missing());
    }
    let duration = info
        .file
        .duration_ms
        .filter(|n| *n > 0)
        .or(detail.summary.runtime_ms)
        .filter(|n| (1..=86400000).contains(n));
    let video = info.streams.iter().find(|t| t.kind == "video");
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();
    let mut burn = false;
    for track in &info.streams {
        if !(0..=1024).contains(&track.stream_index) {
            continue;
        }
        match track.kind.as_str() {
            "audio" => audio.push(describe(track)),
            "subtitle" => {
                let bitmap = track
                    .codec
                    .as_deref()
                    .is_some_and(kinora_cast::bitmap_subtitle);
                let mut row = describe(track);
                row["picture"] = json!(bitmap);
                if selection.subtitle == Some(track.stream_index as u32) {
                    burn = bitmap
                }
                subtitles.push(row)
            }
            _ => (),
        }
    }
    let mut caption = None;
    for (n, sub) in info.subtitles.iter().take(500).enumerate() {
        if valid_sidecar(&sub.path) {
            let index = SIDECAR + n as u32;
            subtitles.push(json!({"index":index,"language":sub.language,"codec":sub.format,"forced":sub.is_forced}));
            if selection.subtitle == Some(index) {
                caption = Some(PathBuf::from(&sub.path))
            }
        }
    }
    if selection
        .audio
        .is_some_and(|i| !audio.iter().any(|a| a["index"] == i))
        || selection
            .subtitle
            .is_some_and(|i| !subtitles.iter().any(|a| a["index"] == i))
    {
        return Err(ApiError::Invalid("Track unavailable".into()));
    }
    let can_convert = video.is_some() && duration.is_some();
    if (selection.audio.is_some() || burn) && !can_convert {
        return Err(ApiError::Invalid(
            "Video duration required for conversion".into(),
        ));
    }
    let height = state.max_transcode_height.unwrap_or(1080).min(1080).min(
        info.file
            .height
            .and_then(|h| h.try_into().ok())
            .filter(|h| *h > 0)
            .unwrap_or(1080),
    );
    // This target is passed only to render(). It can never enter state.casts.
    let target = Target {
        receiver: Ipv4Addr::UNSPECIFIED,
        duration_ms: duration.filter(|_| can_convert).unwrap_or_default() as u64,
        audio: selection.audio,
        subtitle: selection.subtitle.filter(|n| *n < SIDECAR),
        burn_in: burn,
        delay_ms: 0,
        audio_delay_ms: 0,
        external: None,
    };
    let mime = source_type(&path);
    let play = auth::new_token();
    let secret = auth::new_token();
    let reply = json!({"play":play,"durationMs":duration,"positionMs":detail.summary.position_ms,
        "captionWindowMs":window_size(&target),
        "audio":audio,"subtitles":subtitles,"burn":burn,"convert":can_convert,"type":mime,
        "video":video.and_then(|t|t.codec.as_ref()),"item":detail.summary});
    let mut players = state.browsers.lock();
    players.retain(|_, p| p.grant.last.elapsed() < LIFETIME);
    if players.len() >= 128
        || players
            .values()
            .filter(|p| p.grant.owner == s.token_hash)
            .count()
            >= 3
    {
        return Err(ApiError::Busy("Close an existing web player first".into()));
    }
    players.insert(
        play.clone(),
        Arc::new(Player {
            grant: Grant {
                target,
                owner: s.token_hash,
                input: Arc::new(Input::Library { item: id, file }),
                language: None,
                _permit: None,
                height,
                last: Instant::now(),
                slot: Default::default(),
                encoder: Default::default(),
            },
            mime,
            secret: auth::token_hash(&secret),
            caption,
        }),
    );
    Ok((
        [(header::SET_COOKIE, cookie(&play, &secret, &headers))],
        Json(reply),
    )
        .into_response())
}

pub(crate) async fn close(
    State(state): State<Shared>,
    s: Session,
    UrlPath(play): UrlPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let mut players = state.browsers.lock();
    if !players
        .get(&play)
        .is_some_and(|p| p.grant.owner == s.token_hash)
    {
        return Err(missing());
    }
    players.remove(&play);
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie(&play, "", &headers))],
    )
        .into_response())
}

pub(crate) async fn media(
    State(state): State<Shared>,
    UrlPath((play, name)): UrlPath<(String, String)>,
    req: Request,
) -> ApiResult<Response> {
    same_site(req.headers())?;
    let secret = req
        .headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|s| s.to_str().ok())
        .flat_map(|s| s.split(';'))
        .find_map(|s| s.trim().strip_prefix("kinora_play="))
        .filter(|s| s.len() == 43)
        .ok_or_else(missing)?;
    let player = state
        .browsers
        .lock()
        .get(&play)
        .filter(|p| p.grant.last.elapsed() < LIFETIME && p.secret == auth::token_hash(secret))
        .cloned()
        .ok_or_else(missing)?;
    let grant = &player.grant;
    let user = state
        .db
        .session_user(&grant.owner)
        .await?
        .ok_or_else(missing)?;
    let Input::Library { item, file } = *grant.input else {
        return Err(missing());
    };
    let (current, path) = state.db.for_user(user.id).playable_file(item).await?;
    if current != file {
        return Err(missing());
    }
    let active = || grant.last.elapsed() < LIFETIME && state.browsers.lock().contains_key(&play);
    let mut response = if name == "original" {
        let mut r = serve_movie(&state, path, req).await?;
        if r.status().is_success() {
            r.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(player.mime));
        }
        r
    } else if name == "captions.vtt"
        && let Some(sidecar) = &player.caption
    {
        sidecar_text(&state, user.id, &path, sidecar).await?
    } else {
        if (grant.target.duration_ms == 0 && name != "captions.vtt")
            || (name == "captions.vtt" && window_size(&grant.target).is_some())
        {
            return Err(missing());
        }
        let ticket;
        let source = if kinora_core::remote::is_remote(&path) {
            ticket = state.share_ticket(&path).await?;
            (ticket.url(), "http,tcp")
        } else if Path::new(&path).is_absolute() {
            (path.as_str(), "file")
        } else {
            return Err(missing());
        };
        render(&state, grant, user.id, source, name, active).await?
    };
    if !active() {
        return Err(missing());
    }
    let headers = response.headers_mut();
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    Ok(response)
}

async fn sidecar_text(
    state: &AppState,
    user: i64,
    source: &str,
    path: &Path,
) -> ApiResult<Response> {
    let root = Path::new(source).parent().ok_or_else(missing)?;
    let root = tokio::fs::canonicalize(root).await.map_err(|_| missing())?;
    let path = tokio::fs::canonicalize(path).await.map_err(|_| missing())?;
    if !path.starts_with(&root)
        || !tokio::fs::metadata(&path)
            .await
            .is_ok_and(|f| f.is_file() && f.len() <= 8 * 1024 * 1024)
    {
        return Err(missing());
    }
    let _slot = state
        .transcoder
        .reserve_cast(user)
        .ok_or_else(|| ApiError::Busy("Encoder busy".into()))?;
    let mut command = tokio::process::Command::new(state.transcoder.ffmpeg());
    command
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "srt,ass,webvtt",
            "-i",
        ])
        .arg(&path)
        .args(["-map", "0:s:0", "-c:s", "webvtt", "-f", "webvtt", "pipe:1"]);
    let text = tokio::time::timeout(Duration::from_secs(10), encode_part(&mut command, None))
        .await
        .map_err(|_| missing())?
        .map_err(|_| missing())?;
    Ok(([(header::CONTENT_TYPE, "text/vtt")], text).into_response())
}
