//! Cast compatibility profiles. The receiver only sees Kinora's private relay.
//! Each seek starts a fresh event playlist at the requested media time.
use std::{path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use tokio::process::{Child, Command};

pub(crate) const HLS: &str = "application/x-mpegURL";
pub(crate) const INDEX: &str = "index.m3u8";

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    #[default]
    Auto,
    Original,
    #[serde(rename = "1080p")]
    Hd,
    #[serde(rename = "720p")]
    Mobile,
}

#[derive(Clone, Default)]
pub struct Media {
    pub quality: Quality,
    pub video: String,
    pub pixel_format: Option<String>,
    pub width: i64,
    pub height: i64,
    pub video_index: Option<u32>,
    pub audio_index: Option<u32>,
    pub audio: Option<String>,
    pub channels: Option<i64>,
    pub alternate_audio: bool,
    pub duration: Option<f64>,
    pub cache: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plan {
    pub height: Option<u32>,
    pub encode_audio: bool,
}

impl Media {
    pub(crate) fn plan(&self, mime: Option<&str>) -> Option<Plan> {
        let audio_ok = matches!(self.audio.as_deref(), None | Some("aac" | "mp3"))
            && self.channels.unwrap_or(2) <= 2;
        let h264 = self.video == "h264"
            && self.height <= 1080
            && self.width <= 1920
            && self
                .pixel_format
                .as_deref()
                .is_none_or(|f| matches!(f, "yuv420p" | "nv12" | "mediacodec"));
        let direct = match mime {
            Some("video/mp4") => h264 && audio_ok,
            Some("video/webm") => {
                matches!(self.video.as_str(), "vp8" | "vp9")
                    && matches!(self.audio.as_deref(), None | Some("opus" | "vorbis"))
            }
            _ => false,
        };
        let height = match self.quality {
            Quality::Original => return None,
            Quality::Auto if direct && !self.alternate_audio => return None,
            Quality::Auto if h264 => None,
            Quality::Mobile => Some(720),
            Quality::Auto if self.height > 0 && self.height <= 720 => Some(720),
            _ => Some(1080),
        };
        Some(Plan {
            height,
            encode_audio: !audio_ok,
        })
    }
}

/// Own both the process and its private directory for exactly one relay.
pub(crate) struct Job {
    child: Child,
    removed: usize,
    #[cfg(unix)]
    suspended: bool,
    pub dir: tempfile::TempDir,
}

impl Job {
    pub async fn start(
        source: &str,
        media: &Media,
        plan: Plan,
        offset: f64,
        planar: bool,
    ) -> Result<Self> {
        std::fs::create_dir_all(&media.cache)?;
        let dir = tempfile::Builder::new()
            .prefix("cast-")
            .tempdir_in(&media.cache)?;
        let mut cmd = Command::new(kinora_media::tool_path("ffmpeg"));
        cmd.current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-readrate",
                if cfg!(unix) { "1.1" } else { "1" },
            ]);
        // Prebuffer a few segments immediately where the installed FFmpeg
        // supports it. Older desktop builds only support -readrate.
        static BURST: tokio::sync::OnceCell<bool> = tokio::sync::OnceCell::const_new();
        if cfg!(target_os = "android")
            || *BURST
                .get_or_init(|| async {
                    let mut probe = Command::new(kinora_media::tool_path("ffmpeg"));
                    probe
                        .args(["-hide_banner", "-h", "full"])
                        .kill_on_drop(true);
                    probe.output().await.is_ok_and(|o| {
                        String::from_utf8_lossy(&o.stdout).contains("-readrate_initial_burst")
                    })
                })
                .await
        {
            cmd.args(["-readrate_initial_burst", "10"]);
        }
        if offset > 0. {
            cmd.args(["-ss", &format!("{offset:.3}")]);
        }
        // No manifests or nested protocols from untrusted input. Remote URLs
        // are fetched by the application through a loopback-only relay.
        let protocol = if source.starts_with("http://") {
            "http,tcp"
        } else {
            "file"
        };
        cmd.args([
            "-protocol_whitelist",
            protocol,
            "-format_whitelist",
            "mov,matroska,webm,avi,mpegts,mpeg,ogg,flv,asf,mp4,m4a,3gp,3g2,mj2",
            "-i",
        ])
        .arg(source)
        .arg("-map")
        .arg(
            media
                .video_index
                .map_or_else(|| "0:v:0".to_owned(), |id| format!("0:{id}")),
        )
        .arg("-map")
        .arg(
            media
                .audio_index
                .map_or_else(|| "0:a:0?".to_owned(), |id| format!("0:{id}")),
        )
        .args(["-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"]);
        if let Some(h) = plan.height {
            let (w, bitrate) = if h == 720 {
                (1280, "3000k")
            } else {
                (1920, "5500k")
            };
            let scale = format!(
                "scale=w='min(iw,{w})':h='min(ih,{h})':force_original_aspect_ratio=decrease:force_divisible_by=2,fps='min(source_fps,30)'"
            );
            cmd.args(["-vf", &scale, "-b:v", bitrate, "-g", "90"]);
            if cfg!(target_os = "android") {
                cmd.args([
                    "-c:v",
                    "h264_mediacodec",
                    "-ndk_codec",
                    "1",
                    "-pix_fmt",
                    if planar { "yuv420p" } else { "nv12" },
                    "-bf",
                    "0",
                ]);
            } else {
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-pix_fmt",
                    "yuv420p",
                    "-profile:v",
                    "main",
                    "-sc_threshold",
                    "0",
                ]);
            }
        } else {
            cmd.args(["-c:v", "copy", "-bsf:v", "h264_mp4toannexb"]);
        }
        if plan.encode_audio {
            cmd.args(["-c:a", "aac", "-ac", "2", "-b:a", "160k"]);
        } else {
            cmd.args(["-c:a", "copy"]);
        }
        cmd.args([
            "-f",
            "hls",
            "-hls_time",
            "3",
            "-hls_playlist_type",
            "event",
            "-hls_flags",
            "temp_file",
            "-hls_segment_filename",
            "part%06d.ts",
            INDEX,
        ]);
        let child =
            kinora_media::spawn(&mut cmd).context("Cannot start the Chromecast converter")?;
        Ok(Self {
            child,
            dir,
            removed: 0,
            #[cfg(unix)]
            suspended: false,
        })
    }

    pub async fn stop(&mut self) {
        let _ = self.child.kill().await;
    }

    pub fn check(&mut self) -> Result<()> {
        if let Some(status) = self.child.try_wait()? {
            ensure!(
                status.success(),
                "Chromecast conversion failed. Try 720p or another source."
            );
        }
        Ok(())
    }

    /// Keep a minute for receiver retries. A seek always creates a new
    /// playlist, so segments older than that can be discarded.
    pub async fn maintain(&mut self, position: f64) -> Result<()> {
        let index = tokio::fs::read_to_string(self.dir.path().join(INDEX)).await?;
        let mut end = 0.;
        let mut expired = 0;
        for duration in index.lines().filter_map(|line| {
            line.strip_prefix("#EXTINF:")?
                .split(',')
                .next()?
                .parse::<f64>()
                .ok()
        }) {
            end += duration;
            if end + 60. < position {
                expired += 1;
            }
        }
        while self.removed < expired {
            let path = self.dir.path().join(format!("part{:06}.ts", self.removed));
            match tokio::fs::remove_file(path).await {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => break,
                _ => self.removed += 1,
            }
        }
        // Throttle even while the viewer pauses. Only signal a child we
        // still own and haven't reaped.
        let ahead = end - position;
        #[cfg(unix)]
        if let Some(pid) = self
            .child
            .id()
            .and_then(|id| rustix::process::Pid::from_raw(id as i32))
        {
            use rustix::process::{Signal, kill_process};
            if !self.suspended && ahead > 45. {
                kill_process(pid, Signal::STOP)?;
                self.suspended = true;
            } else if self.suspended && ahead < 20. {
                kill_process(pid, Signal::CONT)?;
                self.suspended = false;
            }
        }
        ensure!(
            ahead < 300.,
            "Cast buffer full. Resume casting from the saved position."
        );
        Ok(())
    }

    pub async fn ready(&mut self) -> Result<()> {
        let index = self.dir.path().join(INDEX);
        while !tokio::fs::try_exists(&index).await? {
            self.check()?;
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        Ok(())
    }
}

/// Rebase external WebVTT cues to the new playlist's origin, including a
/// subtitle that is already on screen at the seek point.
pub(crate) fn captions(original: &[u8], offset: f64) -> Vec<u8> {
    fn parse(time: &str) -> Option<u64> {
        let (clock, ms) = time.split_once('.')?;
        let seconds = clock.split(':').try_fold(0u64, |v, part| {
            v.checked_mul(60)?.checked_add(part.parse().ok()?)
        })?;
        seconds.checked_mul(1000)?.checked_add(ms.parse().ok()?)
    }
    fn stamp(ms: u64) -> String {
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    }
    if offset <= 0. {
        return original.to_vec();
    }
    let shift = (offset * 1000.).round() as u64;
    let mut out = String::from("WEBVTT\n\n");
    for cue in String::from_utf8_lossy(original).split("\n\n") {
        let Some((timing, body)) = cue.split_once('\n') else {
            continue;
        };
        let Some((start, end)) = timing.split_once(" --> ") else {
            continue;
        };
        let (end, settings) = end.split_at(end.find(' ').unwrap_or(end.len()));
        if let (Some(a), Some(b)) = (parse(start), parse(end))
            && b > shift
        {
            out.push_str(&format!(
                "{} --> {}{}\n{}\n\n",
                stamp(a.saturating_sub(shift)),
                stamp(b - shift),
                settings,
                body.trim_end()
            ));
        }
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_only_converts_incompatible_streams() {
        let mut media = Media {
            video: "h264".into(),
            audio: Some("aac".into()),
            channels: Some(2),
            height: 1080,
            width: 1920,
            ..Default::default()
        };
        assert_eq!(media.plan(Some("video/mp4")), None);
        let copy = Some(Plan {
            height: None,
            encode_audio: false,
        });
        assert_eq!(media.plan(Some("video/x-matroska")), copy);
        assert_eq!(media.plan(None), copy);
        media.alternate_audio = true;
        assert_eq!(media.plan(Some("video/mp4")), copy);
        media.channels = Some(6);
        assert_eq!(
            media.plan(None),
            Some(Plan {
                height: None,
                encode_audio: true
            })
        );
        media.pixel_format = Some("yuv420p10le".into());
        assert_eq!(media.plan(None).unwrap().height, Some(1080));
        media.video = "hevc".into();
        media.pixel_format = None;
        assert_eq!(media.plan(Some("video/mp4")).unwrap().height, Some(1080));
        media.quality = Quality::Mobile;
        assert_eq!(media.plan(None).unwrap().height, Some(720));
        media.quality = Quality::Original;
        assert_eq!(media.plan(None), None);
    }

    #[tokio::test]
    async fn discard_old_segments_and_keep_the_retry_window() {
        let dir = tempfile::tempdir().unwrap();
        let child = Command::new(kinora_media::tool_path("ffmpeg"))
            .arg("-version")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut job = Job {
            child,
            dir,
            removed: 0,
            #[cfg(unix)]
            suspended: false,
        };
        job.child.wait().await.unwrap();
        std::fs::write(
            job.dir.path().join(INDEX),
            "#EXTM3U\n#EXTINF:3.0,\npart000000.ts\n#EXTINF:6.0,\npart000001.ts\n",
        )
        .unwrap();
        let old = job.dir.path().join("part000000.ts");
        let recent = job.dir.path().join("part000001.ts");
        std::fs::write(&old, []).unwrap();
        std::fs::write(&recent, []).unwrap();
        job.maintain(65.).await.unwrap();
        assert!(!old.exists() && recent.exists());
    }

    #[test]
    fn seek_preserves_overlapping_and_future_subtitles() {
        let vtt=b"WEBVTT\n\n00:01.000 --> 00:04.000\nOld\n\n29:01.000 --> 29:05.100\nHej!\n\n01:02:04.200 --> 01:02:05.100 align:start\nLater\n";
        let adjusted = String::from_utf8(captions(vtt, 1742.5)).unwrap();
        assert!(!adjusted.contains("Old"));
        assert!(adjusted.contains("00:00:00.000 --> 00:00:02.600\nHej!"));
        assert!(adjusted.contains("00:33:01.700 --> 00:33:02.600 align:start"));
    }
}
