//! Cast compatibility profiles. The receiver only sees Kinora's private relay.
//! Keep a fixed timeline for movies even while FFmpeg is still working.
use crate::vod::Vod;
use std::{path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use tokio::process::{Child, Command};

pub(crate) const HLS: &str = "application/x-mpegurl";
pub(crate) const INDEX: &str = "index.m3u8";

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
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
    /// Seconds relative to the video. Positive means later, as in mpv.
    pub audio_delay: f64,
    pub duration: Option<f64>,
    pub cache: PathBuf,
    /// Never replace a failed or stalled stream copy with an encode. The
    /// caller has its own fallback, sized for the machine it runs on.
    pub copy_only: bool,
    /// Ask FFmpeg for a larger initial reserve on a slow receiver network.
    pub extra_reserve: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plan {
    pub height: Option<u32>,
    pub encode_audio: bool,
    pub fmp4: bool,
}

// Cache the installed codec list, never the transient availability of a hardware slot.
pub(crate) async fn encoder_available() -> bool {
    static AVAILABLE: tokio::sync::OnceCell<bool> = tokio::sync::OnceCell::const_new();
    *AVAILABLE
        .get_or_init(|| async {
            let name = if cfg!(target_os = "android") {
                "h264_mediacodec"
            } else {
                "libx264"
            };
            let mut cmd = Command::new(kinora_media::tool_path("ffmpeg"));
            cmd.args(["-hide_banner", "-encoders"]).kill_on_drop(true);
            cmd.output().await.is_ok_and(|o| {
                o.status.success()
                    && String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .any(|line| line.split_whitespace().nth(1) == Some(name))
            })
        })
        .await
}

impl Media {
    fn audio_filter(&self) -> Option<String> {
        if self.audio_index.is_none() && self.audio.is_none() {
            return None;
        }
        let ms = (self.audio_delay * 1000.).round() as i64;
        match ms {
            0 => None,
            1.. => Some(format!("adelay={ms}:all=1")),
            // Trim relative to the first decoded sample, not the beginning
            // of the movie. Keep the original PTS origin for resumed HLS.
            _ => Some(format!(
                "aresample=48000,atrim=start_sample={},asetpts=PTS-{}/1000/TB",
                ms.unsigned_abs().saturating_mul(48),
                ms.unsigned_abs()
            )),
        }
    }

    pub(crate) fn plan(&self, mime: Option<&str>) -> Option<Plan> {
        let adjust = self.audio_filter().is_some();
        let audio_ok = !adjust
            && matches!(self.audio.as_deref(), None | Some("aac" | "mp3"))
            && self.channels.unwrap_or(2) <= 2;
        let h264 = self.video == "h264"
            && self.height <= 1080
            && self.width <= 1920
            && self
                .pixel_format
                .as_deref()
                .is_none_or(|f| matches!(f, "yuv420p" | "nv12" | "mediacodec"));
        // The server can retry on its own encoded playlist. Keep the
        // phone's format policy unchanged and always use fMP4 for HEVC.
        let hevc = self.copy_only
            && self.video == "hevc"
            && (1..=3840).contains(&self.width)
            && (1..=2160).contains(&self.height)
            && Vod::new(self.duration, 0.).is_some();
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
            Quality::Auto if direct && !self.alternate_audio && !adjust => {
                return None;
            }
            Quality::Auto if h264 || hevc => None,
            Quality::Mobile => Some(720),
            Quality::Auto if self.height > 0 && self.height <= 720 => Some(720),
            _ => Some(1080),
        };
        Some(Plan {
            height,
            // Do not carry MP3 or multichannel audio into a TS rendition.
            encode_audio: !audio_ok
                || self.audio.as_deref() == Some("mp3")
                || self.quality == Quality::Mobile,
            fmp4: hevc || self.quality == Quality::Mobile,
        })
    }
}

/// Own both the process and its private directory for exactly one relay.
pub(crate) enum Preparation {
    Ready,
    UnevenKeyframes,
}

pub(crate) struct Job {
    child: Child,
    removed: usize,
    pub first_visible: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub embedded: Option<crate::Subtitles>,
    pub fmp4: bool,
    pub offset: f64,
    pub start: f64,
    pub vod: Option<Vod>,
    pub copy: bool,
    pub ready_until: f64,
    pub has_audio: bool,
    #[cfg(unix)]
    suspended: bool,
    pub dir: tempfile::TempDir,
}

impl Job {
    pub async fn start(
        movie: &crate::Movie,
        media: &Media,
        plan: Plan,
        offset: f64,
        planar: bool,
    ) -> Result<Self> {
        if plan.height.is_some() {
            ensure!(
                encoder_available().await,
                "H.264 encoding unavailable. Choose a Chromecast-compatible H.264 source or Original quality."
            );
        }
        let source = &movie.source;
        let embedded = movie.embedded();
        let vod = Vod::new(media.duration, offset);
        let copy = plan.height.is_none();
        let mp4 = plan.fmp4 || (vod.is_some() && copy);
        let hevc = copy && media.video == "hevc";
        let annex_b = if hevc {
            "hevc_mp4toannexb"
        } else {
            "h264_mp4toannexb"
        };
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
            // A 2x read rate followed by SIGSTOP starves playlist refreshes
            // and can leave the RD HTTP connection idle for 30s or more.
            // Build a reserve once, then publish at playback speed.
            .args(["-nostdin", "-v", "error", "-readrate", "1"]);
        // Prebuffer a few segments immediately where the installed FFmpeg
        // supports it. Older desktop builds only support -readrate.
        static TIMING: tokio::sync::OnceCell<(bool, bool)> = tokio::sync::OnceCell::const_new();
        let (burst, catchup) = if cfg!(target_os = "android") {
            (true, true)
        } else {
            *TIMING
                .get_or_init(|| async {
                    let mut probe = Command::new(kinora_media::tool_path("ffmpeg"));
                    probe
                        .args(["-hide_banner", "-h", "full"])
                        .kill_on_drop(true);
                    let Ok(out) = probe.output().await else {
                        return (false, false);
                    };
                    let help = String::from_utf8_lossy(&out.stdout);
                    (
                        help.contains("-readrate_initial_burst"),
                        help.contains("-readrate_catchup"),
                    )
                })
                .await
        };
        if catchup {
            cmd.args(["-readrate_catchup", "1.5"]);
        }
        if burst {
            cmd.args([
                "-readrate_initial_burst",
                if media.extra_reserve {
                    "36"
                } else if vod.is_some() {
                    "16"
                } else if copy {
                    "32"
                } else {
                    "25"
                },
            ]);
        }
        if embedded.is_some() || (vod.is_some() && copy) {
            // Keep both outputs on the same timeline even when stream
            // copy has to start on a keyframe before the seek target.
            cmd.args(["-copyts", "-start_at_zero"]);
        }
        // Preserve a cue already on screen at a seek. Output-side
        // trimming is frame accurate only when encoding the video.
        let preroll = embedded.is_some() && (vod.is_some() || !copy) && offset > 0.;
        let seek = if preroll {
            (offset - 3.).max(0.)
        } else {
            offset
        };
        if seek > 0. {
            if vod.is_some() && copy {
                cmd.arg("-noaccurate_seek");
            }
            cmd.args(["-ss", &format!("{seek:.3}")]);
        }
        // No manifests or nested protocols from untrusted input. Remote URLs
        // are fetched by the application through a loopback-only relay.
        let protocol = if source.starts_with("http://") {
            cmd.args([
                "-reconnect",
                "1",
                "-reconnect_delay_max",
                "2",
                "-rw_timeout",
                "12000000",
            ]);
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
        .args(["-dn", "-map_metadata", "-1", "-map_chapters", "-1"]);
        cmd.arg("-sn");
        if embedded.is_some() || vod.is_some() {
            cmd.args([
                "-muxdelay",
                "0",
                "-avoid_negative_ts",
                if vod.is_some() {
                    "make_zero"
                } else {
                    "disabled"
                },
            ]);
        }
        if preroll && !copy {
            let time = format!("{offset:.3}");
            cmd.args(["-ss", &time]);
            if !plan.fmp4 && vod.is_none() {
                cmd.args(["-output_ts_offset", &time]);
            }
        }
        if let Some(h) = plan.height {
            let (w, bitrate) = if h == 720 {
                (1280, "3000k")
            } else {
                (1920, "5500k")
            };
            let fps = if cfg!(target_os = "android") && vod.is_some() {
                "clip(round(source_fps),24,30)"
            } else {
                "min(source_fps,30)"
            };
            let scale = format!(
                "scale=w='min(iw,{w})':h='min(ih,{h})':force_original_aspect_ratio=decrease:force_divisible_by=2,fps='{fps}'"
            );
            cmd.args(["-vf", &scale, "-b:v", bitrate]);
            if vod.is_some() {
                if cfg!(target_os = "android") {
                    cmd.args(["-g", "48"]);
                } else {
                    cmd.args(["-g", "60"]);
                }
                cmd.args(["-force_key_frames", "expr:gte(t,n_forced*2)"]);
            } else {
                cmd.args(["-g", "90"]);
            }
            if cfg!(target_os = "android") {
                cmd.args([
                    "-c:v",
                    "h264_mediacodec",
                    "-flags2:v",
                    "+local_header",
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
            cmd.args(["-c:v", "copy"]);
            if hevc {
                cmd.args(["-tag:v", "hvc1"]);
            }
            if !mp4 {
                cmd.args(["-bsf:v", annex_b]);
            }
        }
        if plan.encode_audio {
            if let Some(filter) = media.audio_filter() {
                cmd.args(["-af", &filter]);
            }
            cmd.args(["-c:a", "aac", "-ac", "2", "-b:a", "160k"]);
        } else {
            cmd.args(["-c:a", "copy"]);
        }
        if mp4 {
            cmd.args([
                "-hls_segment_type",
                "fmp4",
                "-hls_fmp4_init_filename",
                "init.mp4",
            ]);
        }
        cmd.args([
            "-f",
            "hls",
            "-hls_time",
            if vod.is_some() { "2" } else { "3" },
            "-hls_playlist_type",
            "event",
            "-hls_flags",
            // Some Android encoders ignore the requested GOP interval.
            // Never withhold the next segment until an arbitrary keyframe.
            if vod.is_some() && (mp4 || cfg!(target_os = "android")) {
                "temp_file+split_by_time"
            } else {
                "temp_file"
            },
            "-hls_segment_filename",
            if mp4 { "part%06d.m4s" } else { "part%06d.ts" },
            INDEX,
        ]);
        if let Some(index) = embedded.and_then(|s| s.index) {
            // Use one demuxer. FFmpeg's HLS muxer can put sparse text in a
            // later segment under load. Flush each cue to a separate output
            // and let the relay select cues by the actual video timestamps.
            cmd.arg("-map").arg(format!("0:{index}")).args([
                "-c:s",
                "webvtt",
                "-flush_packets",
                "1",
                "-fs",
                "8388608",
                "live.vtt",
            ]);
        }
        if vod.is_some() && copy {
            // Capture the original PTS of the same keyframe, in the same pass.
            cmd.arg("-map")
                .arg(
                    media
                        .video_index
                        .map_or_else(|| "0:v:0".to_owned(), |id| format!("0:{id}")),
                )
                .args([
                    "-c:v",
                    "copy",
                    "-frames:v",
                    "1",
                    "-bsf:v",
                    annex_b,
                    "-muxdelay",
                    "0",
                    "-avoid_negative_ts",
                    "disabled",
                    "-flush_packets",
                    "1",
                    "-f",
                    "mpegts",
                    "anchor.ts",
                ]);
        }
        let child = crate::spawn_ffmpeg(cmd)
            .await
            .context("Cannot start the Chromecast converter")?;
        Ok(Self {
            child,
            dir,
            removed: 0,
            first_visible: Default::default(),
            embedded: embedded.cloned(),
            fmp4: mp4,
            offset,
            start: if vod.is_none() && offset > 0. {
                0.5
            } else {
                0.
            },
            vod,
            copy,
            ready_until: 0.,
            has_audio: media.audio_index.is_some() || media.audio.is_some(),
            #[cfg(unix)]
            suspended: false,
        })
    }

    pub async fn cached(&self, current: f64, target: f64) -> bool {
        let Some(vod) = self.vod else { return false };
        let Some(id) = vod.index_at(target - self.offset) else {
            return false;
        };
        if id < self.removed || (self.copy && id != 0 && (current - target).abs() > 8.) {
            return false;
        }
        let ext = if self.fmp4 { "m4s" } else { "ts" };
        tokio::fs::try_exists(self.dir.path().join(format!("part{id:06}.{ext}")))
            .await
            .unwrap_or(false)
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
        let mut hidden = 0;
        for duration in index.lines().filter_map(|line| {
            line.strip_prefix("#EXTINF:")?
                .split(',')
                .next()?
                .parse::<f64>()
                .ok()
        }) {
            end += duration;
            if end + 40. < position {
                hidden += 1;
            }
            if end + 60. < position {
                expired += 1;
            }
        }
        // Retire URIs from both playlists before deleting their files,
        // leaving 20 seconds for outstanding downloads and retries.
        self.first_visible
            .fetch_max(hidden, std::sync::atomic::Ordering::Relaxed);
        while self.removed < expired {
            let ext = if self.fmp4 { "m4s" } else { "ts" };
            let path = self
                .dir
                .path()
                .join(format!("part{:06}.{ext}", self.removed));
            match tokio::fs::remove_file(path).await {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => break,
                _ => self.removed += 1,
            }
        }
        // Throttle even while the viewer pauses. Only signal a child we
        // still own and haven't reaped.
        self.ready_until = end;
        let ahead = end - position;
        #[cfg(unix)]
        if let Some(pid) = self
            .child
            .id()
            .and_then(|id| rustix::process::Pid::from_raw(id as i32))
        {
            use rustix::process::{Signal, kill_process};
            if !self.suspended && ahead > 52. {
                kill_process(pid, Signal::STOP)?;
                self.suspended = true;
            } else if self.suspended && ahead < 48. {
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

    pub async fn ready(&mut self) -> Result<Preparation> {
        let index = self.dir.path().join(INDEX);
        loop {
            self.check()?;
            match tokio::fs::read_to_string(&index).await {
                Ok(list) if self.vod.is_some() && list.contains("#EXTINF:") => {
                    ensure!(has_video_duration(&list), "Cast encoder produced no video");
                    if !self.fmp4 && !aligned(&list) {
                        return Ok(Preparation::UnevenKeyframes);
                    }
                    let mut vod = self.vod.unwrap();
                    if self.copy {
                        let pts = first_time(&self.dir.path().join("anchor.ts")).await?;
                        let delta = self.offset - pts;
                        vod = vod.with_preroll(delta)?;
                        if list.matches("#EXTINF:").count() < vod.first_parts {
                            ensure!(!list.contains("#EXT-X-ENDLIST"), "Missing Cast pre-roll");
                            tokio::time::sleep(Duration::from_millis(60)).await;
                            continue;
                        }
                        vod.join_preroll(self.dir.path()).await?;
                        self.offset = pts;
                        self.start = delta.max(0.);
                    }
                    self.vod = Some(vod);
                    return Ok(Preparation::Ready);
                }
                Ok(list) if playable(&list) => return Ok(Preparation::Ready),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }

    /// The Cast Web Receiver otherwise assumes Main Profile level 3.0.
    /// Use the actual profile, constraint flags and level from the encoder.
    pub async fn codecs(&self) -> Result<Option<String>> {
        use tokio::io::AsyncReadExt;
        let name = if self.fmp4 {
            "init.mp4"
        } else {
            "part000000.ts"
        };
        let mut bytes = Vec::new();
        tokio::fs::File::open(self.dir.path().join(name))
            .await?
            .take(128 * 1024)
            .read_to_end(&mut bytes)
            .await?;
        let audio = if self.has_audio { ",mp4a.40.2" } else { "" };
        if self.fmp4
            && let Some(codec) = hevc_codec(&bytes)
        {
            return Ok(Some(format!("{codec}{audio}")));
        }
        let Some(sps) = bytes.windows(8).find(|b| {
            if self.fmp4 {
                &b[..5] == b"avcC\x01"
            } else {
                b[..4] == [0, 0, 1, 0x67]
            }
        }) else {
            return Ok(None);
        };
        let p = if self.fmp4 { &sps[5..] } else { &sps[4..] };
        Ok(Some(format!(
            "avc1.{:02x}{:02x}{:02x}{audio}",
            p[0], p[1], p[2]
        )))
    }
}

/// ISO/IEC 14496-15 codec string from FFmpeg's HEVC configuration record.
/// Compatibility flags are numbered MSB first. Omit trailing zero constraints.
fn hevc_codec(init: &[u8]) -> Option<String> {
    use std::fmt::Write;
    let record = init.windows(17).find(|b| &b[..5] == b"hvcC\x01")?;
    let profile = record[5];
    let space = ["", "A", "B", "C"][usize::from(profile >> 6)];
    let tier = if profile & 32 == 0 { 'L' } else { 'H' };
    let flags = u32::from_be_bytes(record[6..10].try_into().ok()?).reverse_bits();
    let mut result = format!(
        "hvc1.{space}{}.{flags:X}.{tier}{}",
        profile & 31,
        record[16]
    );
    let constraints = &record[10..16];
    if let Some(last) = constraints.iter().rposition(|b| *b != 0) {
        for byte in &constraints[..=last] {
            write!(result, ".{byte:02X}").ok()?;
        }
    }
    Some(result)
}

#[test]
fn hevc_codec_uses_the_actual_profile_tier_flags_and_level() {
    assert_eq!(
        hevc_codec(b"hvcC\x01\x02\x20\0\0\0\xb0\0\0\0\0\0\x78").as_deref(),
        Some("hvc1.2.4.L120.B0")
    );
    assert_eq!(hevc_codec(b"hvcC\x01"), None);
}

fn has_video_duration(index: &str) -> bool {
    index
        .lines()
        .find_map(|line| line.strip_prefix("#EXTINF:"))
        .and_then(|v| v.split(',').next()?.parse::<f64>().ok())
        .is_some_and(|duration| duration.is_finite() && duration > 0.)
}

fn aligned(index: &str) -> bool {
    let mut parts = index.lines().filter_map(|line| {
        line.strip_prefix("#EXTINF:")?
            .split(',')
            .next()?
            .parse::<f64>()
            .ok()
    });
    let Some(first) = parts.next() else {
        return false;
    };
    let single = parts.next().is_none() && index.contains("#EXT-X-ENDLIST");
    (first - crate::vod::PART).abs() <= 0.25 || (single && first > 0. && first < crate::vod::PART)
}

// Without ENDLIST, Cast treats even an EVENT playlist as live. The last
// three target durations are outside its seekable range (Cast Web Receiver
// streaming protocols). A completed short clip needs no extra buffer.
fn playable(list: &str) -> bool {
    let mut target = 0.;
    let mut duration = 0.;
    for line in list.lines() {
        if let Some(value) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target = value.parse::<f64>().unwrap_or_default();
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            duration += value
                .split(',')
                .next()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or_default();
        } else if line == "#EXT-X-ENDLIST" {
            return duration > 0.;
        }
    }
    // A narrow live window makes the receiver seek to its edge on
    // startup. Leave room for Shaka's five-second safety margin.
    target > 0. && duration >= 3. * target + 6.
}

use kinora_media::webvtt::append_cues;

// Read just the first video presentation timestamp in a TS fragment
// produced by our own FFmpeg. PTS uses a 90 kHz clock (ISO 13818-1).
fn video_pts(prefix: &[u8]) -> Option<u64> {
    for packet in prefix.as_chunks::<188>().0 {
        if packet[0] != 0x47 || packet[1] & 0x40 == 0 || packet[3] & 0x10 == 0 {
            continue;
        }
        let start = if packet[3] & 0x20 != 0 {
            5 + packet[4] as usize
        } else {
            4
        };
        let Some(pes) = packet.get(start..start + 14) else {
            continue;
        };
        if !pes.starts_with(&[0, 0, 1]) || pes[3] & 0xf0 != 0xe0 || pes[7] & 0x80 == 0 {
            continue;
        }
        return Some(
            (u64::from(pes[9] & 14) << 29)
                | (u64::from(pes[10]) << 22)
                | (u64::from(pes[11] >> 1) << 15)
                | (u64::from(pes[12]) << 7)
                | u64::from(pes[13] >> 1),
        );
    }
    None
}

async fn first_time(file: &std::path::Path) -> Result<f64> {
    use tokio::io::AsyncReadExt;
    let mut prefix = Vec::new();
    tokio::fs::File::open(file)
        .await?
        .take(188 * 128)
        .read_to_end(&mut prefix)
        .await?;
    let pts = video_pts(&prefix).context("No video timestamp")?;
    Ok(pts as f64 / 90_000.)
}

pub(crate) async fn subtitle_fragment(
    dir: &std::path::Path,
    id: usize,
    delay: f64,
    mp4_offset: Option<f64>,
    count: usize,
) -> Result<String> {
    let index = tokio::fs::read_to_string(dir.join(INDEX)).await?;
    let mut durations = index.lines().filter_map(|line| {
        line.strip_prefix("#EXTINF:")?
            .split(',')
            .next()?
            .parse::<f64>()
            .ok()
    });
    let previous: f64 = durations.by_ref().take(id).sum();
    let duration: f64 = durations.take(count).sum();
    ensure!(duration > 0., "Missing segment duration");
    let (start, shift) = if mp4_offset.is_some() {
        // The fragmented MP4 timeline starts at zero. WebVTT is rebased
        // below, including a line that spans the seek point.
        (previous, 0i64)
    } else {
        let pts = first_time(&dir.join(format!("part{id:06}.ts"))).await?;
        (pts - delay, (delay * 90_000.).round() as i64)
    };
    let mut result = format!(
        "WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:{}\n\n",
        shift.rem_euclid(1 << 33)
    );
    let bytes = tokio::fs::read(dir.join("live.vtt")).await?;
    append_cues(
        &mut result,
        &bytes,
        mp4_offset.map_or(0., |offset| offset - delay),
        start,
        start + duration,
    );
    Ok(result)
}

/// Rebase external WebVTT cues to the new playlist's origin, including a
/// subtitle that is already on screen at the seek point.
pub(crate) fn captions(original: &[u8], offset: f64) -> Vec<u8> {
    if offset == 0. {
        return original.to_vec();
    }
    let mut result = String::from("WEBVTT\n\n");
    append_cues(&mut result, original, offset, 0., f64::INFINITY);
    result.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_empty_picture_and_off_clock_segments() {
        let empty =
            "#EXTM3U\n#EXT-X-TARGETDURATION:0\n#EXTINF:0.000000,\npart000000.ts\n#EXT-X-ENDLIST";
        assert!(!has_video_duration(empty));
        assert!(!aligned(empty));
        assert!(!playable(empty));
        assert!(aligned("#EXTINF:2.002,\npart000000.ts"));
        assert!(!aligned("#EXTINF:4.000,\npart000000.ts"));
        assert!(!aligned("#EXTINF:0.900,\npart000000.ts"));
        assert!(aligned("#EXTINF:0.900,\npart000000.ts\n#EXT-X-ENDLIST"));
    }

    #[test]
    fn cast_waits_for_a_seekable_event_or_a_completed_clip() {
        let first = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\npart000000.ts\n";
        assert!(!playable(first));
        assert!(!playable(&first.repeat(3)));
        assert!(!playable(&first.replace("4.0", "4.01").repeat(3)));
        assert!(!playable(&first.repeat(4)));
        assert!(playable(&first.repeat(5)));
        assert!(playable(&format!("{first}#EXT-X-ENDLIST\n")));
    }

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
            fmp4: false,
        });
        assert_eq!(media.plan(Some("video/x-matroska")), copy);
        assert_eq!(media.plan(None), copy);
        for delay in [-0.25, 0.25] {
            media.audio_delay = delay;
            let plan = media.plan(Some("video/mp4")).unwrap();
            assert!(plan.encode_audio);
            assert_eq!(plan.height, None);
        }
        media.audio_delay = 0.;
        media.alternate_audio = true;
        assert_eq!(media.plan(Some("video/mp4")), copy);
        media.channels = Some(6);
        assert_eq!(
            media.plan(None),
            Some(Plan {
                height: None,
                encode_audio: true,
                fmp4: false,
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

    #[test]
    fn decoded_audio_moves_relative_to_the_video_after_a_seek() {
        // A 100 ms pulse one second after the seek point. Test the actual
        // samples and timestamps, including a non-zero stream origin.
        for delay in [-0.25, 0.25] {
            let media = Media {
                audio: Some("aac".into()),
                audio_delay: delay,
                ..Default::default()
            };
            let filter = media.audio_filter().unwrap();
            let out = std::process::Command::new(kinora_media::tool_path("ffmpeg"))
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "aevalsrc=if(between(t\\,1\\,1.1)\\,0.5\\,0):s=44100:d=2",
                    "-af",
                    &format!(
                        "asetpts=PTS+720/TB,{filter},asetpts=PTS-720/TB,aresample=48000:first_pts=0"
                    ),
                    "-ac",
                    "1",
                    "-f",
                    "s16le",
                    "pipe:1",
                ])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let start = out
                .stdout
                .as_chunks::<2>()
                .0
                .iter()
                .position(|b| i16::from_le_bytes(*b) > 8000)
                .unwrap();
            assert!(
                (start as f64 / 48000. - (1. + delay)).abs() < 0.002,
                "{start}"
            );
        }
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
            first_visible: Default::default(),
            embedded: None,
            fmp4: false,
            offset: 0.,
            start: 0.,
            copy: true,
            vod: None,
            ready_until: 0.,
            has_audio: false,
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
        job.maintain(45.).await.unwrap();
        assert_eq!(
            job.first_visible.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        assert!(old.exists() && recent.exists());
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
