//! Technical analysis with `ffprobe`.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::tools::tool_path;

/// Longest a single probe may take (network shares can be slow).
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    #[error("ffprobe could not be started ({0}); is FFmpeg installed?")]
    Spawn(std::io::Error),
    #[error("ffprobe timed out")]
    Timeout,
    #[error("ffprobe could not read the file: {0}")]
    Failed(String),
    #[error("unexpected ffprobe output: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Attachment,
    Data,
}

impl StreamKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Subtitle => "subtitle",
            Self::Attachment => "attachment",
            Self::Data => "data",
        }
    }
}

/// One stream of a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInfo {
    pub index: i64,
    pub kind: StreamKind,
    pub codec: Option<String>,
    pub profile: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub frame_rate: Option<f64>,
    /// `HDR10`, `HLG` or `Dolby Vision` when detected.
    pub hdr: Option<String>,
    pub channels: Option<i64>,
    pub channel_layout: Option<String>,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub is_default: bool,
    pub is_forced: bool,
}

/// Everything Kinora keeps from a probe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProbe {
    pub container: Option<String>,
    pub duration_ms: Option<i64>,
    pub bitrate: Option<i64>,
    pub streams: Vec<StreamInfo>,
    /// Container tags with lowercase keys (title, artist, album, track, date, ...).
    pub tags: HashMap<String, String>,
    pub chapters: usize,
}

impl MediaProbe {
    /// The main video stream: the default one, else the first, ignoring cover art.
    pub fn video(&self) -> Option<&StreamInfo> {
        let videos = || {
            self.streams.iter().filter(|s| {
                s.kind == StreamKind::Video
                    && s.codec.as_deref() != Some("mjpeg")
                    && s.codec.as_deref() != Some("png")
            })
        };
        videos().find(|s| s.is_default).or_else(|| videos().next())
    }

    pub fn has_video(&self) -> bool {
        self.video().is_some()
    }

    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.trim().is_empty())
    }
}

/// Probe a local file or URL.
pub async fn probe(path: &Path) -> Result<MediaProbe, ProbeError> {
    let mut cmd = Command::new(tool_path("ffprobe"));
    cmd.args([
        "-v",
        "error",
        "-hide_banner",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-show_chapters",
    ])
    .arg(path)
    .kill_on_drop(true)
    .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: no console flashes while scanning.
        cmd.creation_flags(0x0800_0000);
    }
    let output = tokio::time::timeout(PROBE_TIMEOUT, cmd.output())
        .await
        .map_err(|_| ProbeError::Timeout)?
        .map_err(ProbeError::Spawn)?;
    if !output.status.success() {
        let msg = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(ProbeError::Failed(if msg.is_empty() {
            format!("exit status {}", output.status)
        } else {
            msg
        }));
    }
    parse(&output.stdout)
}

/// Parse `ffprobe -print_format json` output.
pub fn parse(json: &[u8]) -> Result<MediaProbe, ProbeError> {
    let raw: RawProbe =
        serde_json::from_slice(json).map_err(|e| ProbeError::Parse(e.to_string()))?;
    let format = raw.format.unwrap_or_default();
    let streams = raw
        .streams
        .into_iter()
        .filter_map(RawStream::into_info)
        .collect();
    Ok(MediaProbe {
        container: format
            .format_name
            .map(|f| f.split(',').next().unwrap_or(&f).to_string()),
        duration_ms: format
            .duration
            .as_deref()
            .and_then(parse_f64)
            .map(|d| (d * 1000.0).round() as i64),
        bitrate: format.bit_rate.as_deref().and_then(|b| b.parse().ok()),
        streams,
        tags: format
            .tags
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect(),
        chapters: raw.chapters.len(),
    })
}

fn parse_f64(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `24000/1001` → 23.976.
fn parse_rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then(|| (n / d * 1000.0).round() / 1000.0)
}

#[derive(Deserialize)]
struct RawProbe {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
    #[serde(default)]
    chapters: Vec<serde_json::Value>,
}

#[derive(Deserialize, Default)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawStream {
    index: i64,
    codec_type: Option<String>,
    codec_name: Option<String>,
    profile: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    color_transfer: Option<String>,
    channels: Option<i64>,
    channel_layout: Option<String>,
    sample_rate: Option<String>,
    bits_per_raw_sample: Option<String>,
    pix_fmt: Option<String>,
    #[serde(default)]
    disposition: HashMap<String, i64>,
    #[serde(default)]
    tags: HashMap<String, String>,
    #[serde(default)]
    side_data_list: Vec<HashMap<String, serde_json::Value>>,
}

impl RawStream {
    fn into_info(self) -> Option<StreamInfo> {
        let kind = match self.codec_type.as_deref()? {
            "video" => StreamKind::Video,
            "audio" => StreamKind::Audio,
            "subtitle" => StreamKind::Subtitle,
            "attachment" => StreamKind::Attachment,
            _ => StreamKind::Data,
        };
        let tag = |k: &str| {
            self.tags
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(k))
                .map(|(_, v)| v.clone())
        };
        let dolby_vision = self.side_data_list.iter().any(|d| {
            d.get("side_data_type")
                .and_then(|v| v.as_str())
                .is_some_and(|t| t.contains("DOVI"))
        });
        let hdr = if dolby_vision {
            Some("Dolby Vision".to_string())
        } else {
            match self.color_transfer.as_deref() {
                Some("smpte2084") => Some("HDR10".to_string()),
                Some("arib-std-b67") => Some("HLG".to_string()),
                _ => None,
            }
        };
        let bit_depth = self
            .bits_per_raw_sample
            .as_deref()
            .and_then(|b| b.parse().ok())
            .or_else(|| {
                self.pix_fmt
                    .as_deref()
                    .map(|p| {
                        if p.contains("10") {
                            10
                        } else if p.contains("12") {
                            12
                        } else {
                            8
                        }
                    })
                    .filter(|_| kind == StreamKind::Video)
            });
        let frame_rate = self
            .avg_frame_rate
            .as_deref()
            .and_then(parse_rate)
            .or_else(|| self.r_frame_rate.as_deref().and_then(parse_rate));
        Some(StreamInfo {
            index: self.index,
            kind,
            codec: self.codec_name.clone(),
            profile: self.profile.clone(),
            language: tag("language").filter(|l| l != "und"),
            title: tag("title"),
            width: self.width,
            height: self.height,
            frame_rate: if kind == StreamKind::Video {
                frame_rate
            } else {
                None
            },
            hdr,
            channels: self.channels,
            channel_layout: self.channel_layout.clone(),
            sample_rate: self.sample_rate.as_deref().and_then(|s| s.parse().ok()),
            bit_depth,
            is_default: self.disposition.get("default").copied().unwrap_or(0) == 1,
            is_forced: self.disposition.get("forced").copied().unwrap_or(0) == 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "streams": [
        {"index":0,"codec_type":"video","codec_name":"hevc","profile":"Main 10","width":3840,"height":2160,
         "avg_frame_rate":"24000/1001","color_transfer":"smpte2084","pix_fmt":"yuv420p10le","disposition":{"default":1}},
        {"index":1,"codec_type":"audio","codec_name":"eac3","channels":6,"channel_layout":"5.1(side)",
         "sample_rate":"48000","tags":{"language":"eng","title":"Surround"},"disposition":{"default":1}},
        {"index":2,"codec_type":"subtitle","codec_name":"subrip","tags":{"LANGUAGE":"swe"},"disposition":{"forced":1}},
        {"index":3,"codec_type":"video","codec_name":"mjpeg","width":600,"height":900,"disposition":{"attached_pic":1}}
      ],
      "chapters": [{}, {}],
      "format": {"format_name":"matroska,webm","duration":"7265.123000","bit_rate":"18000000",
                 "tags":{"TITLE":"Example","ENCODER":"x"}}
    }"#;

    #[test]
    fn parses_ffprobe_json() {
        let p = parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(p.container.as_deref(), Some("matroska"));
        assert_eq!(p.duration_ms, Some(7_265_123));
        assert_eq!(p.bitrate, Some(18_000_000));
        assert_eq!(p.chapters, 2);
        assert_eq!(p.tag("title"), Some("Example"));
        let v = p.video().unwrap();
        assert_eq!((v.width, v.height), (Some(3840), Some(2160)));
        assert_eq!(v.frame_rate, Some(23.976));
        assert_eq!(v.hdr.as_deref(), Some("HDR10"));
        assert_eq!(v.bit_depth, Some(10));
        let a = &p.streams[1];
        assert_eq!(
            (a.channels, a.language.as_deref(), a.sample_rate),
            (Some(6), Some("eng"), Some(48_000))
        );
        let s = &p.streams[2];
        assert!(s.is_forced);
        assert_eq!(s.language.as_deref(), Some("swe"));
    }

    #[test]
    fn cover_art_is_not_video() {
        let json = r#"{"streams":[{"index":0,"codec_type":"audio","codec_name":"flac"},
            {"index":1,"codec_type":"video","codec_name":"mjpeg"}],"format":{"format_name":"flac"}}"#;
        assert!(!parse(json.as_bytes()).unwrap().has_video());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(b"nope").is_err());
    }

    #[tokio::test]
    async fn probes_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("t.mkv");
        let ok = std::process::Command::new(tool_path("ffmpeg"))
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:duration=2",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=2",
            ])
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-c:a",
                "aac",
                "-metadata:s:a:0",
                "language=fin",
            ])
            .arg(&f)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let p = probe(&f).await.unwrap();
        assert_eq!(p.container.as_deref(), Some("matroska"));
        assert!((p.duration_ms.unwrap() - 2000).abs() < 100);
        assert_eq!(p.video().unwrap().width, Some(160));
        assert_eq!(
            p.streams
                .iter()
                .find(|s| s.kind == StreamKind::Audio)
                .unwrap()
                .language
                .as_deref(),
            Some("fin")
        );

        std::fs::write(dir.path().join("bad.mkv"), b"garbage").unwrap();
        assert!(matches!(
            probe(&dir.path().join("bad.mkv")).await,
            Err(ProbeError::Failed(_))
        ));
    }
}
