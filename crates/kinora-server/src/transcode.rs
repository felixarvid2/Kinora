//! HLS sessions for clients that cannot play a file directly: ffmpeg writes
//! an HLS playlist and MPEG-TS segments into `cache/transcode/<session>/`,
//! and the server hands them out to the account that started the session.
//!
//! - Video is copied when it is already H.264 (8-bit) within the requested
//!   height and bitrate, otherwise encoded with libx264 (`veryfast`), scaled
//!   down to the requested height. Audio is copied when it is AAC or MP3,
//!   otherwise encoded to stereo AAC. Subtitles are not carried (yet).
//! - A session ends when its owner deletes it, when nobody has fetched from
//!   it for [`IDLE`], or when the server stops (ffmpeg is killed with it).
//! - At most [`PER_USER`] sessions per account and `max_jobs` in total run
//!   at once, so one client cannot load the machine with encoders.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub const IDLE: Duration = Duration::from_secs(5 * 60);
pub const PER_USER: usize = 2;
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub copy_video: bool,
    pub copy_audio: bool,
    /// Height to scale to, when encoding smaller than the source.
    pub scale_to: Option<u32>,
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
pub fn ffmpeg_args(input: &Path, dir: &Path, plan: &Plan, req: &Request) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]
        .map(String::from)
        .to_vec();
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
        a.extend(
            [
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
                "-profile:v",
                "high",
            ]
            .map(String::from),
        );
        // A keyframe at every segment boundary, so segments start cleanly.
        a.extend([
            "-force_key_frames".into(),
            format!(
                "expr:gte(t,{:.3}+n_forced*{SEGMENT_SECS})",
                req.start.max(0.0)
            ),
        ]);
        if let Some(kbps) = req.max_video_kbps {
            a.extend([
                "-maxrate".into(),
                format!("{kbps}k"),
                "-bufsize".into(),
                format!("{}k", kbps.saturating_mul(2)),
            ]);
        }
        if let Some(h) = plan.scale_to {
            // Never larger than the source, whose height may be unknown.
            a.extend(["-vf".into(), format!("scale=-2:'trunc(min({h},ih)/2)*2'")]);
        }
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
    max_jobs: usize,
    jobs: Mutex<HashMap<String, Job>>,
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
            max_jobs: max_jobs.max(1),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start ffmpeg and wait until the first segment is listed. Returns the
    /// session id.
    pub async fn start(
        &self,
        user_id: i64,
        item_id: i64,
        input: &Path,
        plan: &Plan,
        req: &Request,
    ) -> Result<String, TranscodeError> {
        let id = new_id();
        let dir = self.root.join(&id);
        {
            let jobs = self.lock();
            if jobs.len() >= self.max_jobs
                || jobs.values().filter(|j| j.user_id == user_id).count() >= PER_USER
            {
                return Err(TranscodeError::Busy);
            }
        }
        std::fs::create_dir_all(&dir)?;
        let log = std::fs::File::create(dir.join("ffmpeg.log"))?;
        let child = tokio::process::Command::new(&self.ffmpeg)
            .args(ffmpeg_args(input, &dir, plan, req))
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
        {
            let mut jobs = self.lock();
            // Checked again: another request may have started meanwhile.
            if jobs.len() >= self.max_jobs
                || jobs.values().filter(|j| j.user_id == user_id).count() >= PER_USER
            {
                drop(jobs);
                let _ = std::fs::remove_dir_all(&dir);
                return Err(TranscodeError::Busy);
            }
            jobs.insert(
                id.clone(),
                Job {
                    user_id,
                    item_id,
                    dir: dir.clone(),
                    child,
                    last_access: Instant::now(),
                },
            );
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if std::fs::read_to_string(dir.join(PLAYLIST)).is_ok_and(|p| p.contains("#EXTINF")) {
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

    /// Running sessions as (session, user, item).
    pub fn sessions(&self) -> Vec<(String, i64, i64)> {
        self.lock()
            .iter()
            .map(|(k, j)| (k.clone(), j.user_id, j.item_id))
            .collect()
    }
}

async fn end(mut job: Job) {
    let _ = job.child.kill().await;
    let _ = tokio::fs::remove_dir_all(&job.dir).await;
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let a = ffmpeg_args(Path::new("/m/Heat.mkv"), Path::new("/t/abc"), &p, &req).join(" ");
        assert!(a.contains("-ss 12.500 -copyts -i /m/Heat.mkv"), "{a}");
        assert!(a.contains("expr:gte(t,12.500+n_forced*4)"), "{a}");
        assert!(
            a.contains("-c:v libx264")
                && a.contains("scale=-2:'trunc(min(360,ih)/2)*2'")
                && a.contains("-maxrate 1500k"),
            "{a}"
        );
        assert!(a.contains("-c:a aac") && a.contains("-f hls"), "{a}");
        assert!(
            a.ends_with("-hls_segment_filename /t/abc/seg%05d.ts /t/abc/index.m3u8"),
            "{a}"
        );
        let copy = ffmpeg_args(
            Path::new("/m/a.mkv"),
            Path::new("/t"),
            &Plan {
                copy_video: true,
                copy_audio: true,
                scale_to: None,
            },
            &Request::default(),
        )
        .join(" ");
        assert!(
            copy.contains("-c:v copy") && copy.contains("-c:a copy") && !copy.contains("-ss"),
            "{copy}"
        );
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
