//! Which H.264 encoder the server's HLS sessions use: libx264 on the
//! processor, or a hardware encoder when one is chosen and works.
//!
//! A hardware encoder is used only after a trial: at start the server
//! encodes one second of a test picture with it, through the same filters
//! a stream uses. An encoder that ffmpeg lacks, whose device is missing or
//! that fails the trial is not used, and the server encodes with libx264.
//! If a stream still fails with a hardware encoder, the session is started
//! again with libx264 and the server keeps to libx264 from then on (see
//! [`crate::transcode::Transcoder`]).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Where `--hw-encoder vaapi` looks when no device is named.
pub const DEFAULT_VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// How long a trial encode may take.
const TRIAL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Encoder {
    /// libx264 on the processor.
    Software,
    /// VAAPI (Intel and AMD graphics on Linux), on this render device.
    Vaapi(PathBuf),
    /// V4L2 memory-to-memory (the Raspberry Pi 4 and other ARM boards).
    V4l2m2m,
    /// NVIDIA NVENC.
    Nvenc,
    /// Intel Quick Sync Video.
    Qsv,
    /// Apple VideoToolbox.
    VideoToolbox,
}

impl Encoder {
    /// ffmpeg's name for the encoder.
    pub fn codec(&self) -> &'static str {
        match self {
            Encoder::Software => "libx264",
            Encoder::Vaapi(_) => "h264_vaapi",
            Encoder::V4l2m2m => "h264_v4l2m2m",
            Encoder::Nvenc => "h264_nvenc",
            Encoder::Qsv => "h264_qsv",
            Encoder::VideoToolbox => "h264_videotoolbox",
        }
    }

    pub fn is_hardware(&self) -> bool {
        *self != Encoder::Software
    }

    /// Options that go before the input.
    pub fn input_args(&self) -> Vec<String> {
        match self {
            Encoder::Vaapi(device) => vec![
                "-vaapi_device".into(),
                device.to_string_lossy().into_owned(),
            ],
            _ => Vec::new(),
        }
    }

    /// The encoder, its quality or bitrate, and the picture filters: scaled
    /// to `scale_to` lines (never taller than the source) and at most
    /// `max_kbps` when given.
    pub fn video_args(&self, scale_to: Option<u32>, max_kbps: Option<u32>) -> Vec<String> {
        self.video_with_subtitles(scale_to, max_kbps, None)
    }

    /// Render image subtitles before resizing and before a hardware upload.
    /// The optional pair is a validated global stream index and delay in ms.
    pub(crate) fn video_with_subtitles(
        &self,
        scale_to: Option<u32>,
        max_kbps: Option<u32>,
        picture: Option<(u32, i64)>,
    ) -> Vec<String> {
        let mut a: Vec<String> = vec!["-c:v".into(), self.codec().into()];
        let quality = |a: &mut Vec<String>, constant: &[&str]| match max_kbps {
            Some(k) => a.extend([
                "-b:v".into(),
                format!("{}k", (k / 4 * 3).max(100)),
                "-maxrate".into(),
                format!("{k}k"),
                "-bufsize".into(),
                format!("{}k", k.saturating_mul(2)),
            ]),
            None => a.extend(constant.iter().map(|s| s.to_string())),
        };
        match self {
            Encoder::Software => {
                a.extend(
                    ["-preset", "veryfast", "-crf", "23", "-profile:v", "high"].map(String::from),
                );
                if let Some(k) = max_kbps {
                    a.extend([
                        "-maxrate".into(),
                        format!("{k}k"),
                        "-bufsize".into(),
                        format!("{}k", k.saturating_mul(2)),
                    ]);
                }
            }
            Encoder::Vaapi(_) => {
                a.extend(["-profile:v", "high"].map(String::from));
                quality(&mut a, &["-qp", "23"]);
            }
            Encoder::Nvenc => {
                a.extend(
                    ["-preset", "fast", "-profile:v", "high", "-forced-idr", "1"].map(String::from),
                );
                quality(&mut a, &["-rc", "vbr", "-cq", "23", "-b:v", "0"]);
            }
            Encoder::Qsv => {
                a.extend(["-profile:v", "high"].map(String::from));
                quality(&mut a, &["-global_quality", "23"]);
            }
            // These two take a bitrate, not a quality level.
            Encoder::V4l2m2m | Encoder::VideoToolbox => {
                if *self == Encoder::VideoToolbox {
                    a.extend(["-profile:v", "high"].map(String::from));
                }
                let k = max_kbps.unwrap_or_else(|| bitrate_for(scale_to));
                a.extend([
                    "-b:v".into(),
                    format!("{k}k"),
                    "-maxrate".into(),
                    format!("{k}k"),
                    "-bufsize".into(),
                    format!("{}k", k.saturating_mul(2)),
                ]);
            }
        }
        let mut filters = scale_to.map(|h| format!("scale=-2:'trunc(min({h},ih)/2)*2'"));
        match self {
            // Frames go to the graphics card as NV12.
            Encoder::Vaapi(_) => {
                let mut f = filters.take().map(|s| s + ",").unwrap_or_default();
                f.push_str("format=nv12,hwupload");
                filters = Some(f);
            }
            _ => {
                let pix = if *self == Encoder::Qsv {
                    "nv12"
                } else {
                    "yuv420p"
                };
                a.extend(["-pix_fmt".into(), pix.into()]);
            }
        }
        if let Some((index, delay)) = picture {
            // PGS and VobSub canvases can be larger or smaller than the
            // video. Match the decoded frame first. Never hold the last
            // caption indefinitely or let the last cue end the programme.
            let tail = filters.map(|f| format!(",{f}")).unwrap_or_default();
            let seconds = delay as f64 / 1000.;
            let graph = format!(
                "[0:{index}]setpts=PTS{seconds:+.3}/TB[caption];\
                 [caption][0:v:0]scale2ref=w=iw:h=ih[scaled][main];\
                 [main][scaled]overlay=eof_action=pass:repeatlast=0{tail}[picture]"
            );
            a.extend(["-filter_complex".into(), graph]);
        } else if let Some(filter) = filters {
            a.extend(["-vf".into(), filter]);
        }
        a
    }
}

/// A bitrate for encoders that need one, by picture height (unknown:
/// the source's own height, so a generous one).
pub fn bitrate_for(height: Option<u32>) -> u32 {
    match height {
        Some(h) if h <= 360 => 1_000,
        Some(h) if h <= 480 => 1_500,
        Some(h) if h <= 720 => 3_000,
        Some(h) if h <= 1080 => 6_000,
        _ => 10_000,
    }
}

/// What `--hw-encoder` asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// libx264 only (the default).
    None,
    /// The first hardware encoder that passes the trial, else libx264.
    Auto,
    /// This one if it passes the trial, else libx264.
    Only(Encoder),
}

impl Choice {
    pub fn parse(s: &str) -> Option<Choice> {
        Some(match s {
            "none" => Choice::None,
            "auto" => Choice::Auto,
            "vaapi" => Choice::Only(Encoder::Vaapi(DEFAULT_VAAPI_DEVICE.into())),
            "v4l2m2m" => Choice::Only(Encoder::V4l2m2m),
            "nvenc" => Choice::Only(Encoder::Nvenc),
            "qsv" => Choice::Only(Encoder::Qsv),
            "videotoolbox" => Choice::Only(Encoder::VideoToolbox),
            _ => {
                let device = s.strip_prefix("vaapi:")?;
                if !device.starts_with('/') {
                    return None;
                }
                Choice::Only(Encoder::Vaapi(device.into()))
            }
        })
    }
}

/// Hardware encoders worth trying on this system, most likely first.
fn candidates() -> Vec<Encoder> {
    let mut list = Vec::new();
    if cfg!(target_os = "macos") {
        list.push(Encoder::VideoToolbox);
    }
    if cfg!(target_os = "linux") {
        let mut devices: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("renderD"))
            })
            .collect();
        devices.sort();
        list.extend(devices.into_iter().map(Encoder::Vaapi));
        list.push(Encoder::V4l2m2m);
    }
    if !cfg!(target_os = "macos") {
        list.push(Encoder::Nvenc);
        list.push(Encoder::Qsv);
    }
    list
}

/// The encoders this ffmpeg was built with.
async fn built_in(ffmpeg: &Path) -> String {
    tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Encode one second of a test picture with `encoder`, scaled as a stream
/// would be. `Err` holds ffmpeg's last line of complaint.
pub async fn trial(ffmpeg: &Path, encoder: &Encoder) -> Result<(), String> {
    if let Encoder::Vaapi(device) = encoder
        && !device.exists()
    {
        return Err(format!("{} does not exist", device.display()));
    }
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"])
        .args(encoder.input_args())
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=24:duration=1",
        ])
        .args(encoder.video_args(Some(480), None))
        .args(["-an", "-f", "mpegts", "-y"])
        .arg(if cfg!(windows) { "NUL" } else { "/dev/null" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = match tokio::time::timeout(TRIAL_TIMEOUT, cmd.output()).await {
        Err(_) => return Err("the trial encode took too long".into()),
        Ok(Err(e)) => return Err(format!("ffmpeg could not start: {e}")),
        Ok(Ok(out)) => out,
    };
    if out.status.success() {
        Ok(())
    } else {
        Err(first_complaint(&String::from_utf8_lossy(&out.stderr)))
    }
}

/// ffmpeg's first line of complaint (the cause; later lines are its
/// consequences), without the `[h264_nvenc @ 0x…]` prefix.
fn first_complaint(stderr: &str) -> String {
    let line = stderr
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("ffmpeg failed");
    let line = match line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
        Some((_, rest)) => rest,
        None => line,
    };
    line.chars().take(200).collect()
}

/// The encoder to use for `choice`, and a line for each hardware encoder
/// tried and why it was not used.
pub async fn choose(ffmpeg: &Path, choice: &Choice) -> (Encoder, Vec<String>) {
    let tries = match choice {
        Choice::None => return (Encoder::Software, Vec::new()),
        Choice::Auto => candidates(),
        Choice::Only(e) => vec![e.clone()],
    };
    let have = built_in(ffmpeg).await;
    let mut notes = Vec::new();
    for e in tries {
        if !have.split_whitespace().any(|w| w == e.codec()) {
            notes.push(format!("{}: not in this ffmpeg", e.codec()));
            continue;
        }
        match trial(ffmpeg, &e).await {
            Ok(()) => return (e, notes),
            Err(why) => notes.push(format!("{}: {why}", e.codec())),
        }
    }
    (Encoder::Software, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(e: &Encoder, scale: Option<u32>, kbps: Option<u32>) -> String {
        e.video_args(scale, kbps).join(" ")
    }

    #[test]
    fn the_cause_is_reported() {
        let err = "[h264_nvenc @ 0x55f9] Cannot load libcuda.so.1\n\
                   [vost#0:0/h264_nvenc @ 0x55f9] Error while opening encoder\n";
        assert_eq!(first_complaint(err), "Cannot load libcuda.so.1");
        assert_eq!(first_complaint(""), "ffmpeg failed");
        assert_eq!(first_complaint("plain words"), "plain words");
    }

    #[test]
    fn choices_parse() {
        assert_eq!(Choice::parse("none"), Some(Choice::None));
        assert_eq!(Choice::parse("auto"), Some(Choice::Auto));
        assert_eq!(
            Choice::parse("vaapi"),
            Some(Choice::Only(Encoder::Vaapi(DEFAULT_VAAPI_DEVICE.into())))
        );
        assert_eq!(
            Choice::parse("vaapi:/dev/dri/renderD129"),
            Some(Choice::Only(Encoder::Vaapi("/dev/dri/renderD129".into())))
        );
        assert_eq!(Choice::parse("vaapi:renderD129"), None);
        assert_eq!(
            Choice::parse("v4l2m2m"),
            Some(Choice::Only(Encoder::V4l2m2m))
        );
        assert_eq!(Choice::parse("x264"), None);
    }

    #[test]
    fn software_encoding_is_as_before() {
        let a = joined(&Encoder::Software, Some(360), Some(1500));
        assert_eq!(
            a,
            "-c:v libx264 -preset veryfast -crf 23 -profile:v high -maxrate 1500k \
             -bufsize 3000k -vf scale=-2:'trunc(min(360,ih)/2)*2' -pix_fmt yuv420p"
        );
        assert!(Encoder::Software.input_args().is_empty());
    }

    #[test]
    fn vaapi_uploads_frames_to_its_device() {
        let e = Encoder::Vaapi("/dev/dri/renderD128".into());
        assert_eq!(e.input_args(), ["-vaapi_device", "/dev/dri/renderD128"]);
        let a = joined(&e, Some(720), None);
        assert!(
            a.starts_with("-c:v h264_vaapi -profile:v high -qp 23"),
            "{a}"
        );
        assert!(
            a.ends_with("-vf scale=-2:'trunc(min(720,ih)/2)*2',format=nv12,hwupload"),
            "{a}"
        );
        let a = joined(&e, None, Some(2000));
        assert!(
            a.contains("-b:v 1500k -maxrate 2000k -bufsize 4000k")
                && a.ends_with("-vf format=nv12,hwupload"),
            "{a}"
        );
    }

    #[test]
    fn bitrate_encoders_get_one_by_height_or_cap() {
        let a = joined(&Encoder::V4l2m2m, Some(720), None);
        assert_eq!(
            a,
            "-c:v h264_v4l2m2m -b:v 3000k -maxrate 3000k -bufsize 6000k \
             -vf scale=-2:'trunc(min(720,ih)/2)*2' -pix_fmt yuv420p"
        );
        assert!(joined(&Encoder::V4l2m2m, None, Some(800)).contains("-b:v 800k"));
        assert!(joined(&Encoder::VideoToolbox, Some(1080), None).contains("-b:v 6000k"));
        assert_eq!(bitrate_for(None), 10_000);
        assert_eq!(bitrate_for(Some(480)), 1_500);
    }

    #[test]
    fn nvenc_and_qsv_use_a_quality_level() {
        let a = joined(&Encoder::Nvenc, None, None);
        assert!(
            a.contains("-forced-idr 1") && a.contains("-cq 23") && a.ends_with("-pix_fmt yuv420p"),
            "{a}"
        );
        let a = joined(&Encoder::Qsv, None, None);
        assert!(
            a.contains("-global_quality 23") && a.ends_with("-pix_fmt nv12"),
            "{a}"
        );
    }
}
