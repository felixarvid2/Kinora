use serde::{Deserialize, Serialize};

/// A point-in-time view of the player, sent to the UI.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    /// What was loaded (path or URL); `None` when idle.
    pub location: Option<String>,
    pub media_title: Option<String>,
    pub idle: bool,
    pub paused: bool,
    /// Waiting for network data.
    pub buffering: bool,
    pub cache_seconds: Option<f64>,
    pub position: f64,
    pub duration: Option<f64>,
    /// Waiting for the new file's tracks and resume settings to be ready.
    pub checking_resume: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_review: Option<crate::ResumeReview>,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub tracks: Vec<Track>,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub secondary_subtitle_track: Option<i64>,
    pub video_track: Option<i64>,
    pub subtitle_delay: f64,
    pub audio_delay: f64,
    pub chapters: Vec<Chapter>,
    pub chapter: Option<i64>,
    pub ab_loop_a: Option<f64>,
    pub ab_loop_b: Option<f64>,
    pub fullscreen: bool,
    pub on_top: bool,
    /// Hardware decoder in use, `None` for software decoding.
    pub hwdec: Option<String>,
    pub video_codec: Option<String>,
    #[serde(skip)]
    pub pixel_format: Option<String>,
    #[serde(skip)]
    pub container_fps: Option<f64>,
    #[serde(skip)]
    pub transfer: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub aspect_override: String,
    pub audio_device: String,
    pub audio_devices: Vec<AudioDevice>,
    pub has_video: bool,
    /// Set by the app while the receiver owns playback.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cast_device: Option<String>,
    /// Confirmed server delivery. Cleared on sender fallback.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cast_server: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

/// One entry of mpv's `track-list`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub title: Option<String>,
    pub language: Option<String>,
    pub codec: Option<String>,
    pub default: bool,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub visual_impaired: bool,
    pub external: bool,
    #[serde(skip)]
    pub external_filename: Option<String>,
    #[serde(skip)]
    pub ff_index: Option<u32>,
    pub selected: bool,
    pub channels: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub title: Option<String>,
    pub time: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

/// Why playback of a file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    /// Reached the end of the file.
    Eof,
    /// Stopped by the user or replaced by another file.
    Stopped,
    /// Could not be played.
    Error,
    Quit,
    Other,
}

impl EndReason {
    pub(crate) fn from_mpv(reason: u32) -> Self {
        use libmpv2_sys as sys;
        match reason {
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF => Self::Eof,
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_STOP => Self::Stopped,
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR => Self::Error,
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_QUIT => Self::Quit,
            _ => Self::Other,
        }
    }
}

/// Events reported by the engine.
// `State` is much larger than the other variants; events are sent at most ~10
// times per second, so boxing it would buy nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayerEvent {
    /// State changed; at most ~10 per second while playing.
    State(PlaybackSnapshot),
    /// A file finished loading and is about to play.
    FileLoaded { location: String },
    /// First video frame ready at the decoder, including paused starts.
    FirstFrame { location: String },
    /// Playback of `location` ended at `position` seconds.
    Ended {
        location: String,
        reason: EndReason,
        position: f64,
        duration: Option<f64>,
        error: Option<String>,
    },
    /// The mpv core shut down (for example, its window was closed with `quit`).
    Shutdown,
}

// ---- parsing of mpv's JSON node properties ----

#[derive(Deserialize)]
struct RawTrack {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    lang: Option<String>,
    codec: Option<String>,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    forced: bool,
    #[serde(default, rename = "hearing-impaired")]
    hearing_impaired: bool,
    #[serde(default, rename = "visual-impaired")]
    visual_impaired: bool,
    #[serde(default)]
    external: bool,
    #[serde(rename = "external-filename")]
    external_filename: Option<String>,
    #[serde(rename = "ff-index")]
    ff_index: Option<i64>,
    #[serde(default)]
    selected: bool,
    #[serde(rename = "demux-channel-count")]
    channels: Option<i64>,
    #[serde(rename = "demux-w")]
    width: Option<i64>,
    #[serde(rename = "demux-h")]
    height: Option<i64>,
}

// Downloaded subtitles keep their language in the filename, even when
// mpv supplies neither a language nor a title for the added track.
fn subtitle_language(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?;
    let mut parts = name.rsplit('.');
    parts.next()?; // extension
    let tag = parts.find(|part| {
        !matches!(
            part.to_ascii_lowercase().as_str(),
            "forced" | "sdh" | "cc" | "default"
        )
    })?;
    parts.next()?; // Require a stem before the tag.
    let mut fields = tag.split(['-', '_']);
    let code = fields.next()?;
    if !(2..=3).contains(&code.len())
        || !code.bytes().all(|c| c.is_ascii_alphabetic())
        || matches!(
            code.to_ascii_lowercase().as_str(),
            "und" | "sub" | "srt" | "ass" | "web" | "hdr" | "vtt" | "mkv"
        )
    {
        return None;
    }
    if !fields.all(|part| {
        (2..=4).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_alphanumeric())
    }) {
        return None;
    }
    Some(tag.replace('_', "-"))
}

pub(crate) fn parse_tracks(json: &str) -> Vec<Track> {
    let raw: Vec<RawTrack> = serde_json::from_str(json).unwrap_or_default();
    raw.into_iter()
        .filter_map(|t| {
            let kind = match t.kind.as_str() {
                "video" => TrackKind::Video,
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            let (mut forced, mut hearing_impaired) = (t.forced, t.hearing_impaired);
            if kind == TrackKind::Subtitle {
                (forced, hearing_impaired) =
                    crate::subtitles::variant(t.title.as_deref(), forced, hearing_impaired);
                if let Some(path) = t.external_filename.as_deref().filter(|_| t.external) {
                    // Only inspect trailing filename flags, never directory names.
                    for suffix in path.rsplit(['/', '\\']).next()?.rsplit('.').skip(1) {
                        match suffix.to_ascii_lowercase().as_str() {
                            "forced" => forced = true,
                            "sdh" | "cc" => hearing_impaired = true,
                            "default" => (),
                            _ => break,
                        }
                    }
                }
            }
            Some(Track {
                id: t.id,
                kind,
                language: t
                    .lang
                    .filter(|lang| !lang.trim().is_empty() && !lang.eq_ignore_ascii_case("und"))
                    .or_else(|| {
                        if kind == TrackKind::Subtitle && t.external {
                            subtitle_language(t.external_filename.as_deref()?)
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        if kind != TrackKind::Video {
                            crate::subtitles::title_language(t.title.as_deref())
                        } else {
                            None
                        }
                    }),
                title: t.title,
                codec: t.codec,
                default: t.default,
                forced,
                hearing_impaired,
                visual_impaired: t.visual_impaired,
                external: t.external,
                external_filename: t.external_filename,
                ff_index: t.ff_index.and_then(|i| i.try_into().ok()),
                selected: t.selected,
                channels: t.channels,
                width: t.width,
                height: t.height,
            })
        })
        .collect()
}

pub(crate) fn parse_chapters(json: &str) -> Vec<Chapter> {
    #[derive(Deserialize)]
    struct Raw {
        title: Option<String>,
        time: f64,
    }
    serde_json::from_str::<Vec<Raw>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(|c| Chapter {
            title: c.title,
            time: c.time,
        })
        .collect()
}

pub(crate) fn parse_audio_devices(json: &str) -> Vec<AudioDevice> {
    #[derive(Deserialize)]
    struct Raw {
        name: String,
        #[serde(default)]
        description: String,
    }
    serde_json::from_str::<Vec<Raw>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(|d| AudioDevice {
            name: d.name,
            description: d.description,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_tags_survive_reload_without_overriding_embedded_metadata() {
        let tracks = parse_tracks(
            r#"[
            {"id":1,"type":"sub","external":true,"external-filename":"/cache/provider-123.swe.srt"},
            {"id":2,"type":"sub","lang":"und","external":true,"external-filename":"show.pt-BR.forced.vtt"},
            {"id":3,"type":"sub","lang":"eng","external":true,"external-filename":"show.fr.srt"},
            {"id":4,"type":"sub","external":true,"external-filename":"/cache.en/movie.srt"}
        ]"#,
        );
        assert_eq!(tracks[0].language.as_deref(), Some("swe"));
        assert_eq!(tracks[1].language.as_deref(), Some("pt-BR"));
        assert!(tracks[1].forced);
        assert_eq!(tracks[2].language.as_deref(), Some("eng"));
        assert_eq!(tracks[3].language, None);
    }

    #[test]
    fn parses_track_list() {
        let json = r#"[
            {"id":1,"type":"video","codec":"h264","demux-w":1920,"demux-h":1080,"selected":true,"default":true},
            {"id":1,"type":"audio","lang":"swe","codec":"aac","demux-channel-count":6,"title":"Svenska","visual-impaired":true},
            {"id":2,"type":"sub","lang":"eng","external":true,"external-filename":"/movie.srt","ff-index":0,"forced":true}
        ]"#;
        let t = parse_tracks(json);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].kind, TrackKind::Video);
        assert_eq!(t[0].width, Some(1920));
        assert_eq!(t[1].channels, Some(6));
        assert!(t[1].visual_impaired);
        assert_eq!(t[1].title.as_deref(), Some("Svenska"));
        assert!(t[2].external && t[2].forced);
        assert_eq!(t[2].external_filename.as_deref(), Some("/movie.srt"));
        assert_eq!(t[2].ff_index, Some(0));
        assert!(!serde_json::to_string(&t).unwrap().contains("movie.srt"));
    }

    #[test]
    fn malformed_json_gives_empty_lists() {
        assert!(parse_tracks("not json").is_empty());
        assert!(parse_chapters("").is_empty());
    }

    #[test]
    fn parses_chapters_and_devices() {
        assert_eq!(
            parse_chapters(r#"[{"title":"Intro","time":0.0},{"time":60.5}]"#)[1].time,
            60.5
        );
        let d = parse_audio_devices(r#"[{"name":"auto","description":"Autoselect device"}]"#);
        assert_eq!(d[0].description, "Autoselect device");
    }
}
