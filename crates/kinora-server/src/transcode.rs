//! HLS sessions for clients that cannot play a file directly: ffmpeg writes
//! an HLS playlist and MPEG-TS segments into `cache/transcode/<session>/`,
//! and the server hands them out to the account that started the session.
//!
//! - Video is copied when it is already H.264 (8-bit) within the requested
//!   height and bitrate, otherwise encoded with libx264 (`veryfast`) or the
//!   hardware encoder chosen at start (see [`crate::hwenc`]), scaled down
//!   to the requested height. Audio is copied when it is AAC or MP3,
//!   otherwise encoded to stereo AAC. Subtitles are not carried (yet).
//! - A session ends when its owner deletes it, when nobody has fetched from
//!   it for [`IDLE`], when the client hangs up before it started, or when
//!   the server stops. ffmpeg is then killed and the folder removed.
//! - At most `max_jobs` sessions run at once, so clients cannot load the
//!   machine with encoders, and one account may hold at most [`PER_USER`]
//!   of them and never all (unless there is only one), so another account
//!   can still start one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::hwenc::Encoder;

pub const IDLE: Duration = Duration::from_secs(5 * 60);
pub const PER_USER: usize = 2;

fn per_user(max_jobs: usize) -> usize {
    PER_USER.min(max_jobs.saturating_sub(1)).max(1)
}
const PLAYLIST: &str = "index.m3u8";
const SEGMENT_SECS: u32 = 4;

/// What the client asked for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    /// Largest picture height the client wants (e.g. 720).
    pub max_height: Option<u32>,
    /// Video bitrate cap in kbit/s; forces encoding.
    pub max_video_kbps: Option<u32>,
    /// Where to start, in seconds.
    pub start: f64,
}

/// The source's main streams, from the library's probe.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub video_codec: Option<String>,
    pub video_profile: Option<String>,
    pub height: Option<u32>,
    pub audio_codec: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub copy_video: bool,
    pub copy_audio: bool,
    /// Height to scale to, when encoding smaller than the source.
    pub scale_to: Option<u32>,
}

impl Plan {
    /// Never encode taller than `cap`, a small server's limit (on a
    /// Raspberry Pi, 720 keeps one stream in real time). A stream that is
    /// copied is left as it is: copying costs the server almost nothing.
    pub fn capped(mut self, src: &Source, cap: Option<u32>) -> Self {
        if let Some(cap) = cap
            && !self.copy_video
            && self.scale_to.or(src.height).is_none_or(|h| h > cap)
        {
            self.scale_to = Some(cap.max(144) & !1);
        }
        self
    }
}

/// Decide what to copy and what to encode.
pub fn plan(src: &Source, req: &Request) -> Plan {
    let codec = src
        .video_codec
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let ten_bit = src
        .video_profile
        .as_deref()
        .is_some_and(|p| p.contains("10") || p.contains("4:2:2") || p.contains("4:4:4"));
    let fits = match (req.max_height, src.height) {
        (Some(max), Some(h)) => h <= max,
        (Some(_), None) => false,
        (None, _) => true,
    };
    let copy_video = codec == "h264" && !ten_bit && fits && req.max_video_kbps.is_none();
    let scale_to = match (req.max_height, src.height) {
        (Some(max), Some(h)) if h > max => Some(max),
        (Some(max), None) => Some(max),
        _ => None,
    }
    .filter(|_| !copy_video)
    // Encoders need even sizes.
    .map(|h| h.max(144) & !1);
    let audio = src
        .audio_codec
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    Plan {
        copy_video,
        copy_audio: matches!(audio.as_str(), "aac" | "mp3"),
        scale_to,
    }
}

/// The ffmpeg command line for a session.
/// Demuxers that open other files or URLs named inside the input (a
/// playlist, a manifest, a filter graph, an image sequence, a stream
/// description), which a file in a library must not make ffmpeg do.
const OPENS_OTHERS: &[&str] = &[
    "concat",
    "dash",
    "hls",
    "image2",
    "imf",
    "lavfi",
    "rtp",
    "rtsp",
    "sap",
    "sdp",
    "webm_dash_manifest",
];

/// The demuxers `ffmpeg -demuxers` lists, less [`OPENS_OTHERS`], as a
/// `-format_whitelist`; `None` when the list cannot be read.
pub fn safe_demuxers(listing: &str) -> Option<String> {
    let names: Vec<&str> = listing
        .lines()
        .skip_while(|l| l.trim() != "--")
        .skip(1)
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let flags = parts.next()?;
            let name = parts.next()?;
            flags.starts_with('D').then_some(name)
        })
        .flat_map(|n| n.split(','))
        .filter(|n| !OPENS_OTHERS.contains(n))
        .collect();
    (names.len() > 10).then(|| names.join(","))
}

fn demuxer_list(ffmpeg: &Path) -> Option<String> {
    let out = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-demuxers"])
        .output()
        .ok()?;
    safe_demuxers(&String::from_utf8_lossy(&out.stdout))
}

pub fn ffmpeg_args(
    input: &Path,
    dir: &Path,
    plan: &Plan,
    req: &Request,
    formats: Option<&str>,
    encoder: &Encoder,
) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]
        .map(String::from)
        .to_vec();
    // Only the protocol the input needs: a playlist file in a library then
    // cannot make ffmpeg fetch anything else (a local file stays local; a
    // file on a share is read from the local stream proxy over HTTP).
    let remote = input.to_string_lossy().starts_with("http://");
    a.extend([
        "-protocol_whitelist".into(),
        if remote { "http,tcp" } else { "file" }.into(),
    ]);
    if let Some(formats) = formats {
        a.extend(["-format_whitelist".into(), formats.to_string()]);
    }
    if !plan.copy_video {
        a.extend(encoder.input_args());
    }
    if req.start > 0.0 {
        a.extend(["-ss".into(), format!("{:.3}", req.start)]);
    }
    // Keep the file's own timestamps, so a stream started part-way through
    // still says where in the film it is (players show positions from
    // them; the segments start at 0 rather than the MPEG-TS default 1.4 s).
    a.push("-copyts".into());
    a.extend(["-i".into(), input.to_string_lossy().into_owned()]);
    a.extend(["-map", "0:v:0?", "-map", "0:a:0?", "-sn", "-dn"].map(String::from));
    if plan.copy_video {
        a.extend(["-c:v", "copy"].map(String::from));
    } else {
        a.extend(encoder.video_args(plan.scale_to, req.max_video_kbps));
        // A keyframe at every segment boundary, so segments start cleanly.
        a.extend([
            "-force_key_frames".into(),
            format!(
                "expr:gte(t,{:.3}+n_forced*{SEGMENT_SECS})",
                req.start.max(0.0)
            ),
        ]);
    }
    if plan.copy_audio {
        a.extend(["-c:a", "copy"].map(String::from));
    } else {
        a.extend(["-c:a", "aac", "-b:a", "160k", "-ac", "2"].map(String::from));
    }
    a.extend(
        [
            "-muxdelay",
            "0",
            "-muxpreload",
            "0",
            "-f",
            "hls",
            "-hls_time",
            &SEGMENT_SECS.to_string(),
            "-hls_list_size",
            "0",
            "-hls_playlist_type",
            "event",
            "-hls_segment_type",
            "mpegts",
            "-start_number",
            "0",
        ]
        .map(String::from),
    );
    a.extend([
        "-hls_segment_filename".into(),
        dir.join("seg%05d.ts").to_string_lossy().into_owned(),
        dir.join(PLAYLIST).to_string_lossy().into_owned(),
    ]);
    a
}

/// File names a session serves: its playlist and `segNNNNN.ts`.
pub fn servable(name: &str) -> bool {
    name == PLAYLIST
        || name
            .strip_prefix("seg")
            .and_then(|r| r.strip_suffix(".ts"))
            .is_some_and(|n| n.len() == 5 && n.bytes().all(|b| b.is_ascii_digit()))
}

struct Job {
    user_id: i64,
    item_id: i64,
    dir: PathBuf,
    child: tokio::process::Child,
    last_access: Instant,
    /// Keeps the URL of a file on a share working while ffmpeg reads it.
    _ticket: Option<Arc<kinora_network::Ticket>>,
}

#[derive(Debug, thiserror::Error)]
pub enum TranscodeError {
    #[error("too many transcodes are running; stop one first")]
    Busy,
    #[error("ffmpeg could not start: {0}")]
    Spawn(String),
    #[error("ffmpeg failed: {0}")]
    Failed(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub struct Transcoder {
    root: PathBuf,
    ffmpeg: PathBuf,
    /// `-format_whitelist`, read from ffmpeg the first time it is needed.
    formats: std::sync::OnceLock<Option<String>>,
    max_jobs: usize,
    jobs: Mutex<HashMap<String, Job>>,
    casting: Mutex<Vec<i64>>,
    /// The server is stopping: no session starts any more.
    closed: std::sync::atomic::AtomicBool,
    /// The video encoder; back to libx264 for good after a hardware
    /// encoder fails a stream.
    encoder: Mutex<Encoder>,
}

pub(crate) struct CastSlot<'a>(&'a Transcoder, i64);
impl Drop for CastSlot<'_> {
    fn drop(&mut self) {
        let mut active = self.0.casting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = active.iter().position(|u| *u == self.1) {
            active.swap_remove(i);
        }
    }
}

fn new_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Transcoder {
    /// Sessions go below `root` (wiped at start: nothing there outlives a
    /// run of the server).
    pub fn new(root: PathBuf, ffmpeg: PathBuf, max_jobs: usize) -> Self {
        let _ = std::fs::remove_dir_all(&root);
        Self {
            root,
            ffmpeg,
            formats: std::sync::OnceLock::new(),
            max_jobs: max_jobs.max(1),
            jobs: Mutex::new(HashMap::new()),
            casting: Mutex::new(Vec::new()),
            closed: std::sync::atomic::AtomicBool::new(false),
            encoder: Mutex::new(Encoder::Software),
        }
    }

    /// Encode video with `encoder` (chosen by [`crate::hwenc::choose`]).
    pub fn set_encoder(&self, encoder: Encoder) {
        *self.encoder.lock().unwrap_or_else(|e| e.into_inner()) = encoder;
    }

    /// The video encoder in use.
    pub fn encoder(&self) -> Encoder {
        self.encoder
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The ffmpeg this server runs.
    pub fn ffmpeg(&self) -> &Path {
        &self.ffmpeg
    }

    /// Sessions one account may hold: [`PER_USER`], but always leaving one
    /// slot for someone else when there is more than one.
    fn per_user(&self) -> usize {
        per_user(self.max_jobs)
    }

    fn full(&self, jobs: &HashMap<String, Job>, user_id: i64) -> bool {
        let active = self.casting.lock().unwrap_or_else(|e| e.into_inner());
        self.closed.load(std::sync::atomic::Ordering::SeqCst)
            || jobs.len() + active.len() >= self.max_jobs
            || jobs.values().filter(|j| j.user_id == user_id).count()
                + active.iter().filter(|id| **id == user_id).count()
                >= self.per_user()
    }

    pub(crate) fn reserve_cast(&self, user: i64) -> Option<CastSlot<'_>> {
        let jobs = self.lock();
        if self.full(&jobs, user) {
            return None;
        }
        self.casting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(user);
        Some(CastSlot(self, user))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start ffmpeg and wait until the first segment is listed. Returns the
    /// session id. When a hardware encoder fails, the session is started
    /// again with libx264, which the server then keeps to.
    pub async fn start(
        &self,
        user_id: i64,
        item_id: i64,
        input: &Path,
        plan: &Plan,
        req: &Request,
        ticket: Option<kinora_network::Ticket>,
    ) -> Result<String, TranscodeError> {
        let encoder = self.encoder();
        let ticket = ticket.map(Arc::new);
        if plan.copy_video || !encoder.is_hardware() {
            return self
                .run(user_id, item_id, input, plan, req, ticket, &encoder)
                .await;
        }
        match self
            .run(user_id, item_id, input, plan, req, ticket.clone(), &encoder)
            .await
        {
            Err(TranscodeError::Failed(why)) => {
                tracing::warn!(
                    "{} failed a stream ({why}); encoding with libx264 from now on",
                    encoder.codec()
                );
                self.set_encoder(Encoder::Software);
                self.run(
                    user_id,
                    item_id,
                    input,
                    plan,
                    req,
                    ticket,
                    &Encoder::Software,
                )
                .await
            }
            other => other,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        user_id: i64,
        item_id: i64,
        input: &Path,
        plan: &Plan,
        req: &Request,
        ticket: Option<Arc<kinora_network::Ticket>>,
        encoder: &Encoder,
    ) -> Result<String, TranscodeError> {
        let id = new_id();
        let dir = self.root.join(&id);
        {
            let jobs = self.lock();
            if self.full(&jobs, user_id) {
                return Err(TranscodeError::Busy);
            }
        }
        std::fs::create_dir_all(&dir)?;
        let log = std::fs::File::create(dir.join("ffmpeg.log"))?;
        let child = tokio::process::Command::new(&self.ffmpeg)
            .args(ffmpeg_args(
                input,
                &dir,
                plan,
                req,
                self.formats
                    .get_or_init(|| demuxer_list(&self.ffmpeg))
                    .as_deref(),
                encoder,
            ))
            // A file on a share is read from the local stream proxy, which
            // a system HTTP proxy must not intercept.
            .env("no_proxy", "127.0.0.1,localhost")
            .env("NO_PROXY", "127.0.0.1,localhost")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| TranscodeError::Spawn(e.to_string()))?;
        // Checked again: another request may have started meanwhile.
        let refused = {
            let mut jobs = self.lock();
            if self.full(&jobs, user_id) {
                Some(child)
            } else {
                let job = Job {
                    user_id,
                    item_id,
                    dir: dir.clone(),
                    child,
                    last_access: Instant::now(),
                    _ticket: ticket,
                };
                jobs.insert(id.clone(), job);
                None
            }
        };
        if let Some(mut child) = refused {
            // ffmpeg first: it would write into the folder again.
            let _ = child.kill().await;
            remove(&dir).await;
            return Err(TranscodeError::Busy);
        }
        let mut waiting = Waiting {
            transcoder: self,
            id: Some(id.clone()),
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if std::fs::read_to_string(dir.join(PLAYLIST)).is_ok_and(|p| p.contains("#EXTINF")) {
                waiting.id = None;
                return Ok(id);
            }
            let exited = {
                let mut jobs = self.lock();
                match jobs.get_mut(&id).map(|j| j.child.try_wait()) {
                    Some(Ok(Some(status))) => Some(status.success()),
                    Some(_) => None,
                    None => Some(false),
                }
            };
            match exited {
                // A very short file can finish before the first check.
                Some(true)
                    if std::fs::read_to_string(dir.join(PLAYLIST))
                        .is_ok_and(|p| p.contains("#EXTINF")) =>
                {
                    waiting.id = None;
                    return Ok(id);
                }
                Some(_) => {
                    let log = std::fs::read_to_string(dir.join("ffmpeg.log")).unwrap_or_default();
                    self.stop(&id, user_id).await;
                    let last = log
                        .lines()
                        .last()
                        .unwrap_or("no output")
                        .chars()
                        .take(300)
                        .collect();
                    return Err(TranscodeError::Failed(last));
                }
                None => {}
            }
            if Instant::now() > deadline {
                self.stop(&id, user_id).await;
                return Err(TranscodeError::Failed(
                    "no segment within 30 seconds".into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The path of `name` in session `id`, if `user_id` owns it.
    pub fn file(&self, id: &str, user_id: i64, name: &str) -> Option<PathBuf> {
        if !servable(name) {
            return None;
        }
        let mut jobs = self.lock();
        let job = jobs.get_mut(id).filter(|j| j.user_id == user_id)?;
        job.last_access = Instant::now();
        Some(job.dir.join(name))
    }

    /// Stop a session `user_id` owns; returns whether there was one.
    pub async fn stop(&self, id: &str, user_id: i64) -> bool {
        let job = {
            let mut jobs = self.lock();
            match jobs.get(id) {
                Some(j) if j.user_id == user_id => jobs.remove(id),
                _ => None,
            }
        };
        match job {
            Some(j) => {
                end(j).await;
                true
            }
            None => false,
        }
    }

    /// End sessions idle for longer than `idle`; returns how many.
    pub async fn reap(&self, idle: Duration) -> usize {
        let stale: Vec<Job> = {
            let mut jobs = self.lock();
            let ids: Vec<String> = jobs
                .iter()
                .filter(|(_, j)| j.last_access.elapsed() > idle)
                .map(|(k, _)| k.clone())
                .collect();
            ids.into_iter().filter_map(|k| jobs.remove(&k)).collect()
        };
        let n = stale.len();
        for j in stale {
            tracing::info!(item = j.item_id, "ending an idle transcode");
            end(j).await;
        }
        n
    }

    /// End every session and start no more: the server is stopping.
    pub async fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        let all: Vec<Job> = self.lock().drain().map(|(_, j)| j).collect();
        for j in all {
            end(j).await;
        }
    }

    /// The ffmpeg processes that are running, by process id.
    pub fn processes(&self) -> Vec<u32> {
        self.lock().values().filter_map(|j| j.child.id()).collect()
    }

    /// Running sessions as (session, user, item).
    pub fn sessions(&self) -> Vec<(String, i64, i64)> {
        self.lock()
            .iter()
            .map(|(k, j)| (k.clone(), j.user_id, j.item_id))
            .collect()
    }
}

/// A session whose first segment is not there yet. When the client hangs up
/// meanwhile, the request is dropped and nobody ever learns the session's
/// id, so it is ended here rather than after [`IDLE`].
struct Waiting<'a> {
    transcoder: &'a Transcoder,
    id: Option<String>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let Some(job) = self
            .id
            .take()
            .and_then(|id| self.transcoder.lock().remove(&id))
        else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(end(job));
        }
    }
}

async fn end(mut job: Job) {
    let _ = job.child.kill().await;
    remove(&job.dir).await;
}

/// Remove a session's folder. Windows can hold on to the files of a program
/// for a moment after its end, so this tries for two seconds.
async fn remove(dir: &std::path::Path) {
    for _ in 0..20 {
        match tokio::fs::remove_dir_all(dir).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::debug!(error = %e, "the transcoding folder is still in use");
            }
            _ => return,
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tracing::warn!(dir = %dir.display(), "could not remove a transcoding folder");
}

#[cfg(test)]
mod tests {

    #[test]
    fn one_account_never_holds_every_slot() {
        assert_eq!(per_user(1), 1, "a single slot is first come, first served");
        assert_eq!(per_user(2), 1);
        assert_eq!(per_user(3), 2);
        assert_eq!(per_user(32), PER_USER);
    }

    use super::*;

    #[test]
    fn a_height_cap_limits_encoding_only() {
        let src = |codec: &str, h| Source {
            video_codec: Some(codec.into()),
            height: Some(h),
            audio_codec: Some("aac".into()),
            ..Default::default()
        };
        let any = Request::default();
        // H.264 at 1080p is copied, cap or not.
        let h264 = src("h264", 1080);
        let copied = plan(&h264, &any).capped(&h264, Some(720));
        assert!(copied.copy_video && copied.scale_to.is_none());
        // HEVC at 2160p must be encoded: at most 720 lines.
        let hevc = src("hevc", 2160);
        assert_eq!(
            plan(&hevc, &any).capped(&hevc, Some(720)).scale_to,
            Some(720)
        );
        // A smaller request stays smaller; a smaller source is not enlarged.
        let small = Request {
            max_height: Some(480),
            ..Default::default()
        };
        assert_eq!(
            plan(&hevc, &small).capped(&hevc, Some(720)).scale_to,
            Some(480)
        );
        let sd = src("mpeg4", 576);
        assert_eq!(plan(&sd, &any).capped(&sd, Some(720)).scale_to, None);
        // Without a cap nothing changes.
        assert_eq!(plan(&hevc, &any).capped(&hevc, None).scale_to, None);
    }

    fn src(codec: &str, profile: &str, height: u32, audio: &str) -> Source {
        Source {
            video_codec: Some(codec.into()),
            video_profile: Some(profile.into()),
            height: Some(height),
            audio_codec: Some(audio.into()),
        }
    }

    #[test]
    fn copies_what_fits_and_encodes_the_rest() {
        let any = Request::default();
        let p720 = Request {
            max_height: Some(720),
            ..Default::default()
        };
        assert_eq!(
            plan(&src("h264", "High", 1080, "aac"), &any),
            Plan {
                copy_video: true,
                copy_audio: true,
                scale_to: None
            }
        );
        assert_eq!(
            plan(&src("h264", "High", 1080, "ac3"), &p720),
            Plan {
                copy_video: false,
                copy_audio: false,
                scale_to: Some(720)
            }
        );
        assert_eq!(
            plan(&src("hevc", "Main 10", 720, "aac"), &p720),
            Plan {
                copy_video: false,
                copy_audio: true,
                scale_to: None
            }
        );
        assert!(
            !plan(&src("h264", "High 10", 720, "aac"), &any).copy_video,
            "10-bit H.264 is not widely playable"
        );
        let capped = Request {
            max_video_kbps: Some(2000),
            ..Default::default()
        };
        assert!(!plan(&src("h264", "High", 480, "aac"), &capped).copy_video);
        let odd = Request {
            max_height: Some(481),
            ..Default::default()
        };
        assert_eq!(
            plan(&src("hevc", "Main", 1080, "aac"), &odd).scale_to,
            Some(480)
        );
    }

    #[test]
    fn the_command_line_writes_hls_into_the_session_folder() {
        let p = Plan {
            copy_video: false,
            copy_audio: false,
            scale_to: Some(360),
        };
        let req = Request {
            start: 12.5,
            max_video_kbps: Some(1500),
            ..Default::default()
        };
        let a = ffmpeg_args(
            Path::new("/m/Heat.mkv"),
            Path::new("/t/abc"),
            &p,
            &req,
            None,
            &Encoder::Software,
        )
        .join(" ");
        assert!(a.contains("-ss 12.500 -copyts -i /m/Heat.mkv"), "{a}");
        assert!(a.contains("expr:gte(t,12.500+n_forced*4)"), "{a}");
        assert!(
            a.contains("-c:v libx264")
                && a.contains("scale=-2:'trunc(min(360,ih)/2)*2'")
                && a.contains("-maxrate 1500k"),
            "{a}"
        );
        assert!(a.contains("-c:a aac") && a.contains("-f hls"), "{a}");
        let dir = Path::new("/t/abc");
        let tail = format!(
            "-hls_segment_filename {} {}",
            dir.join("seg%05d.ts").display(),
            dir.join("index.m3u8").display()
        );
        assert!(a.ends_with(&tail), "{a}");
        let copy = ffmpeg_args(
            Path::new("/m/a.mkv"),
            Path::new("/t"),
            &Plan {
                copy_video: true,
                copy_audio: true,
                scale_to: None,
            },
            &Request::default(),
            Some("matroska,mov"),
            &Encoder::Vaapi("/dev/dri/renderD128".into()),
        )
        .join(" ");
        // Copying needs no encoder, nor its device.
        assert!(!copy.contains("vaapi"), "{copy}");
        assert!(
            copy.contains("-c:v copy") && copy.contains("-c:a copy") && !copy.contains("-ss"),
            "{copy}"
        );
        assert!(
            copy.contains(
                "-protocol_whitelist file -format_whitelist matroska,mov -copyts -i /m/a.mkv"
            ),
            "{copy}"
        );
        let share = ffmpeg_args(
            Path::new("http://127.0.0.1:9/t/abc/a.mkv"),
            Path::new("/t"),
            &Plan::default(),
            &Request::default(),
            None,
            &Encoder::Software,
        )
        .join(" ");
        assert!(share.contains("-protocol_whitelist http,tcp"), "{share}");
        let hw = ffmpeg_args(
            Path::new("/m/Heat.mkv"),
            Path::new("/t"),
            &p,
            &req,
            None,
            &Encoder::Vaapi("/dev/dri/renderD128".into()),
        )
        .join(" ");
        assert!(
            hw.contains("-vaapi_device /dev/dri/renderD128 -ss 12.500 -copyts -i /m/Heat.mkv")
                && hw.contains("-c:v h264_vaapi")
                && hw.contains("format=nv12,hwupload")
                && hw.contains("expr:gte(t,12.500+n_forced*4)"),
            "{hw}"
        );
    }

    #[test]
    fn demuxers_that_open_other_inputs_are_left_out() {
        let listing = "File formats:\n D. = Demuxing supported\n .E = Muxing supported\n --\n D  aac  raw AAC\n DE concat  Virtual concatenation\n D  hls  Apple HLS\n D  image2  image2 sequence\n D  lavfi  filters\n D  matroska,webm  Matroska\n  E mp4  MP4\n D  mov,mp4,m4a,3gp,3g2,mj2  QuickTime\n D  mpegts  MPEG-TS\n D  sdp  SDP\n D  ogg  Ogg\n D  avi  AVI\n D  asf  ASF\n D  flac  FLAC\n";
        let list = safe_demuxers(listing).unwrap();
        assert_eq!(
            list,
            "aac,matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,mpegts,ogg,avi,asf,flac"
        );
        assert_eq!(safe_demuxers("nothing useful"), None);
    }

    #[test]
    fn only_the_playlist_and_segments_are_served() {
        assert!(servable("index.m3u8") && servable("seg00042.ts"));
        for bad in [
            "ffmpeg.log",
            "../library.db",
            "seg1.ts",
            "seg0000a.ts",
            "seg00001.ts/x",
            "",
        ] {
            assert!(!servable(bad), "{bad}");
        }
    }
}
