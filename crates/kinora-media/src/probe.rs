//! Technical analysis with `ffprobe`.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::Path;
use std::time::Duration;

use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::tools::tool_path;

/// Longest a single probe may take (network shares can be slow).
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// Most streams kept from one answer, in file order. A real file has a few dozen
/// at most, and every stream becomes a row in `media_streams`, so a hostile file
/// that names thousands is cut here instead of growing the library.
const MAX_STREAMS: usize = 128;

/// Most tags kept for the container and for each stream, in document order.
/// A real file has a few dozen; the rest of a hostile answer is skipped.
const MAX_TAGS: usize = 64;

/// Most side-data blocks read from one stream. HDR detection needs at most two.
const MAX_SIDE_DATA: usize = 32;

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
    let output = tokio::time::timeout(PROBE_TIMEOUT, crate::start::output(&mut cmd))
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
///
/// Every list is read up to a cap ([`MAX_STREAMS`], [`MAX_TAGS`],
/// [`MAX_SIDE_DATA`]), so a hostile answer costs time in its own bytes but
/// cannot grow the library without bound; a file that is not UTF-8 is read
/// lossily and numbers that are negative, zero or too large are ignored.
pub fn parse(json: &[u8]) -> Result<MediaProbe, ProbeError> {
    let raw = from_json(json).map_err(|e| ProbeError::Parse(e.to_string()))?;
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
        duration_ms: format.duration.as_deref().and_then(duration_ms),
        bitrate: format
            .bit_rate
            .as_deref()
            .and_then(|b| b.parse::<i64>().ok())
            .filter(|b| *b > 0),
        streams,
        tags: format
            .tags
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect(),
        chapters: raw.chapters,
    })
}

/// `ffprobe` writes UTF-8, but a tag can hold bytes from the file that are not;
/// they are replaced instead of failing the whole answer.
fn from_json(json: &[u8]) -> Result<RawProbe, serde_json::Error> {
    match std::str::from_utf8(json) {
        Ok(text) => serde_json::from_str(text),
        Err(_) => serde_json::from_str(&String::from_utf8_lossy(json)),
    }
}

/// Milliseconds from ffprobe's seconds, for a duration that is finite, not
/// negative and fits in an `i64`; `N/A`, `-1` and `1e308` are ignored.
fn duration_ms(seconds: &str) -> Option<i64> {
    let ms = seconds.parse::<f64>().ok()? * 1000.0;
    (ms.is_finite() && ms >= 0.0 && ms <= i64::MAX as f64).then(|| ms.round() as i64)
}

/// `24000/1001` → 23.976. A zero, negative or non-finite rate is ignored.
fn parse_rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    let rate = (n / d * 1000.0).round() / 1000.0;
    (d > 0.0 && n > 0.0 && rate.is_finite() && rate > 0.0).then_some(rate)
}

/// Read at most the first `N` entries of a list and skip the rest, so the caller
/// still sees the fields after a list longer than the cap.
fn first_n<'de, D, T, const N: usize>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct FirstN<T, const N: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for FirstN<T, N> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "a list")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut kept = Vec::new();
            while kept.len() < N {
                let Some(value) = seq.next_element()? else {
                    return Ok(kept);
                };
                kept.push(value);
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(kept)
        }
    }

    d.deserialize_seq(FirstN::<T, N>(PhantomData))
}

/// Read at most the first `N` entries of an object and skip the rest.
fn first_map<'de, D, const N: usize>(d: D) -> Result<HashMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct FirstMap<const N: usize>;

    impl<'de, const N: usize> Visitor<'de> for FirstMap<N> {
        type Value = HashMap<String, String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut kept = HashMap::new();
            while kept.len() < N {
                let Some((key, value)) = map.next_entry()? else {
                    return Ok(kept);
                };
                kept.insert(key, value);
            }
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(kept)
        }
    }

    d.deserialize_map(FirstMap::<N>)
}

/// Count the chapters without keeping them, so a long chapter list costs time in
/// the answer but no memory.
fn count_chapters<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    struct Count;

    impl<'de> Visitor<'de> for Count {
        type Value = usize;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "a list")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<usize, A::Error> {
            let mut count = 0;
            while seq.next_element::<IgnoredAny>()?.is_some() {
                count += 1;
            }
            Ok(count)
        }
    }

    d.deserialize_seq(Count)
}

// `deserialize_with` names a function, not a cap, so each field gets a wrapper
// with its own constant.
fn streams<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RawStream>, D::Error> {
    first_n::<D, RawStream, MAX_STREAMS>(d)
}

fn tags<'de, D: Deserializer<'de>>(d: D) -> Result<HashMap<String, String>, D::Error> {
    first_map::<D, MAX_TAGS>(d)
}

fn side_data<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<HashMap<String, serde_json::Value>>, D::Error> {
    first_n::<D, HashMap<String, serde_json::Value>, MAX_SIDE_DATA>(d)
}

#[derive(Deserialize)]
struct RawProbe {
    #[serde(default, deserialize_with = "streams")]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
    #[serde(default, deserialize_with = "count_chapters")]
    chapters: usize,
}

#[derive(Deserialize, Default)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
    #[serde(default, deserialize_with = "tags")]
    tags: HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawStream {
    /// A stream without an index cannot be stored in `media_streams`; it is
    /// skipped instead of failing the whole answer.
    #[serde(default)]
    index: Option<i64>,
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
    #[serde(default, deserialize_with = "tags")]
    tags: HashMap<String, String>,
    #[serde(default, deserialize_with = "side_data")]
    side_data_list: Vec<HashMap<String, serde_json::Value>>,
}

impl RawStream {
    fn into_info(self) -> Option<StreamInfo> {
        let index = self.index?;
        let attached_pic = self.disposition.get("attached_pic").copied().unwrap_or(0) == 1;
        let kind = match self.codec_type.as_deref()? {
            // Cover art is not a stream to play; it is kept as an attachment.
            "video" if attached_pic => StreamKind::Attachment,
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
            .and_then(|b| b.parse::<i64>().ok())
            .filter(|b| *b > 0)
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
            index,
            kind,
            codec: self.codec_name.clone(),
            profile: self.profile.clone(),
            language: tag("language").filter(|l| l != "und"),
            title: tag("title"),
            width: self.width.filter(|w| *w > 0),
            height: self.height.filter(|h| *h > 0),
            frame_rate: if kind == StreamKind::Video {
                frame_rate
            } else {
                None
            },
            hdr,
            channels: self.channels.filter(|c| *c > 0),
            channel_layout: self.channel_layout.clone(),
            sample_rate: self
                .sample_rate
                .as_deref()
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|r| *r > 0),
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

    #[test]
    fn no_streams_or_format_is_an_empty_probe() {
        for json in [
            r#"{}"#,
            r#"{"streams":[],"chapters":[]}"#,
            r#"{"format":null}"#,
        ] {
            let p = parse(json.as_bytes()).unwrap();
            assert!(p.streams.is_empty(), "{json}");
            assert!(!p.has_video(), "{json}");
            assert_eq!(p.container, None, "{json}");
            assert_eq!(p.duration_ms, None, "{json}");
            assert_eq!(p.bitrate, None, "{json}");
            assert_eq!(p.chapters, 0, "{json}");
        }
    }

    #[test]
    fn more_than_max_streams_are_not_kept() {
        let mut json = String::from(r#"{"streams":["#);
        for i in 0..20_000 {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                r#"{{"index":{i},"codec_type":"audio","codec_name":"aac"}}"#
            ));
        }
        json.push_str(r#"],"format":{"format_name":"matroska"}}"#);

        let start = std::time::Instant::now();
        let p = parse(json.as_bytes()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));

        assert_eq!(p.streams.len(), MAX_STREAMS);
        assert_eq!(p.streams[0].index, 0);
        assert_eq!(p.streams[MAX_STREAMS - 1].index, MAX_STREAMS as i64 - 1);
        // The fields after the list are read even when the list is cut.
        assert_eq!(p.container.as_deref(), Some("matroska"));
    }

    #[test]
    fn more_than_max_tags_are_not_kept() {
        let entries = |prefix: &str| {
            (0..200)
                .map(|i| format!(r#""{prefix}{i}":"v{i}""#))
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut json = String::from(
            r#"{"streams":[{"index":0,"codec_type":"audio","codec_name":"aac","tags":{"#,
        );
        json.push_str(&entries("s"));
        json.push_str(r#"}}],"format":{"tags":{"#);
        json.push_str(&entries("f"));
        json.push_str(r#"}}}"#);
        let raw = from_json(json.as_bytes()).unwrap();
        assert_eq!(raw.streams[0].tags.len(), MAX_TAGS);
        assert_eq!(
            raw.streams[0].tags.get("s0").map(String::as_str),
            Some("v0")
        );
        assert!(
            raw.streams[0]
                .tags
                .contains_key(&format!("s{}", MAX_TAGS - 1))
        );
        assert!(!raw.streams[0].tags.contains_key(&format!("s{MAX_TAGS}")));
        let p = parse(json.as_bytes()).unwrap();
        assert_eq!(p.tags.len(), MAX_TAGS);
        assert_eq!(p.tag("f0"), Some("v0"));
    }

    #[test]
    fn more_than_max_side_data_is_not_kept() {
        // 200 is well past the cap and does not follow it, so raising the cap
        // fails this test.
        let mut blocks = (0..200)
            .map(|i| format!(r#"{{"side_data_type":"S{i}"}}"#))
            .collect::<Vec<_>>();
        blocks.push(r#"{"side_data_type":"DOVI configuration record"}"#.to_string());
        let blocks = blocks.join(",");
        let json = format!(
            r#"{{"streams":[{{"index":0,"codec_type":"video","codec_name":"hevc",
                "side_data_list":[{blocks}]}}]}}"#
        );
        assert_eq!(parse(json.as_bytes()).unwrap().streams[0].hdr, None);

        let json = r#"{"streams":[{"index":0,"codec_type":"video","codec_name":"hevc",
            "side_data_list":[{"side_data_type":"DOVI configuration record"}]}]}"#;
        assert_eq!(
            parse(json.as_bytes()).unwrap().streams[0].hdr.as_deref(),
            Some("Dolby Vision")
        );
    }

    #[test]
    fn a_stream_without_an_index_is_skipped() {
        let json = r#"{"streams":[
            {"codec_type":"video","codec_name":"h264"},
            {"index":4,"codec_type":"video","codec_name":"hevc"}
        ]}"#;
        let p = parse(json.as_bytes()).unwrap();
        assert_eq!(p.streams.len(), 1);
        assert_eq!(p.video().unwrap().index, 4);
    }

    #[test]
    fn durations_and_bitrates_are_sane() {
        for (duration, expected) in [
            ("7265.123000", Some(7_265_123)),
            ("0", Some(0)),
            ("-12.5", None),
            ("N/A", None),
            ("NaN", None),
            ("1e308", None),
            ("9223372036854775807", None),
        ] {
            let json = format!(r#"{{"format":{{"duration":"{duration}"}}}}"#);
            assert_eq!(
                parse(json.as_bytes()).unwrap().duration_ms,
                expected,
                "{duration}"
            );
        }
        for (bit_rate, expected) in [
            ("18000000", Some(18_000_000)),
            ("0", None),
            ("-1", None),
            ("N/A", None),
            ("99999999999999999999999", None),
        ] {
            let json = format!(r#"{{"format":{{"bit_rate":"{bit_rate}"}}}}"#);
            assert_eq!(
                parse(json.as_bytes()).unwrap().bitrate,
                expected,
                "{bit_rate}"
            );
        }
    }

    #[test]
    fn absurd_frame_rates_are_ignored() {
        for rate in [
            "0/0",
            "24000/0",
            "-24000/1001",
            "1e308/1e-8",
            "1/1e9",
            "nonsense",
            "24",
        ] {
            assert_eq!(parse_rate(rate), None, "{rate}");
        }
        for (rate, expected) in [("24000/1001", 23.976), ("25/1", 25.0), ("1e6/1e6", 1.0)] {
            assert_eq!(parse_rate(rate), Some(expected), "{rate}");
        }
    }

    #[test]
    fn negative_and_huge_numbers_are_ignored() {
        let json = r#"{
          "streams":[{"index":0,"codec_type":"video","codec_name":"h264",
            "width":-1920,"height":0,"channels":-2,"sample_rate":"-48000",
            "bits_per_raw_sample":"-10","pix_fmt":"yuv420p",
            "avg_frame_rate":"0/0","r_frame_rate":"1e308/1e-8"}],
          "format":{"format_name":"matroska","duration":"-1","bit_rate":"-1"}
        }"#;
        let p = parse(json.as_bytes()).unwrap();
        assert_eq!((p.duration_ms, p.bitrate), (None, None));
        let s = &p.streams[0];
        assert_eq!(
            (s.width, s.height, s.channels, s.sample_rate),
            (None, None, None, None)
        );
        assert_eq!(s.frame_rate, None);
        // The bit depth falls back to the pixel format when the tag is nonsense.
        assert_eq!(s.bit_depth, Some(8));
    }

    #[test]
    fn cover_art_is_an_attachment() {
        let json = r#"{"streams":[
            {"index":0,"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}},
            {"index":1,"codec_type":"video","codec_name":"gif","disposition":{"attached_pic":1}},
            {"index":2,"codec_type":"video","codec_name":"h264","width":1920,"height":1080}
        ]}"#;
        let p = parse(json.as_bytes()).unwrap();
        assert_eq!(p.streams[0].kind, StreamKind::Attachment);
        assert_eq!(p.streams[1].kind, StreamKind::Attachment);
        assert_eq!(p.video().unwrap().index, 2);
    }

    #[test]
    fn an_unknown_codec_is_kept() {
        let json = r#"{"streams":[
            {"index":0,"codec_type":"video","codec_name":"made-up"},
            {"index":1,"codec_type":"something-new","codec_name":"x"}
        ]}"#;
        let p = parse(json.as_bytes()).unwrap();
        assert_eq!(p.streams[0].codec.as_deref(), Some("made-up"));
        assert_eq!(p.streams[0].kind, StreamKind::Video);
        assert_eq!(p.streams[1].kind, StreamKind::Data);
    }

    #[test]
    fn malformed_answers_are_errors() {
        for json in [
            &b""[..],
            &b"[]"[..],
            &br#"{"streams":null}"#[..],
            &br#"{"format":"matroska"}"#[..],
            &br#"{"streams":{"index":0}}"#[..],
            &br#"{"format":{"duration":12}}"#[..],
            &br#"{"format":{"tags":{"title":"\ud800"}}}"#[..],
        ] {
            assert!(parse(json).is_err(), "{:?}", String::from_utf8_lossy(json));
        }
    }

    #[test]
    fn an_answer_that_is_not_utf8_is_read_lossily() {
        let mut json = br#"{"format":{"tags":{"title":"Caf"#.to_vec();
        json.push(0xE9);
        json.extend_from_slice(br#""}}}"#);
        assert_eq!(parse(&json).unwrap().tag("title"), Some("Caf\u{FFFD}"));
    }

    #[test]
    fn deep_nesting_does_not_panic() {
        let nested = |before: &str, after: &str| {
            let mut json = String::from(before);
            json.push_str(&"[".repeat(100_000));
            json.push_str(&"]".repeat(100_000));
            json.push_str(after);
            json
        };

        // An unknown field is skipped without recursion, so 100 000 levels of
        // real JSON (not one unterminated string) are read whole.
        let unknown = nested(r#"{"streams":[{"index":0,"codec_type":"video","x":"#, "}]}");
        let start = std::time::Instant::now();
        assert!(parse(unknown.as_bytes()).is_ok());
        assert!(start.elapsed() < Duration::from_secs(2));

        // A side-data value is parsed, so serde_json's recursion limit cuts it
        // instead of overflowing the stack.
        let side_data = nested(
            r#"{"streams":[{"index":0,"codec_type":"video","side_data_list":[{"depth":"#,
            "}]}]}",
        );
        let start = std::time::Instant::now();
        let r = parse(side_data.as_bytes());
        assert!(r.is_err(), "deep nesting parsed: {r:?}");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_huge_chapter_list_is_counted_without_being_kept() {
        let chapters = vec![r#"{"title":"Chapter","time_base":"1/1000"}"#; 100_000].join(",");
        let json = format!(r#"{{"chapters":[{chapters}]}}"#);

        let start = std::time::Instant::now();
        let p = parse(json.as_bytes()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(p.chapters, 100_000);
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
