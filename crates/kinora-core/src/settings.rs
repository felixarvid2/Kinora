//! Typed application settings.
//!
//! Settings are persisted by `kinora-db` as one JSON document per section, so
//! adding a field never needs a database migration: missing fields fall back to
//! their defaults through `#[serde(default)]`.

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// All user-configurable settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppSettings {
    pub interface: InterfaceSettings,
    pub playback: PlaybackSettings,
    pub library: LibrarySettings,
    pub metadata: MetadataSettings,
    pub subtitles: SubtitleSettings,
}

impl AppSettings {
    /// Names of the persisted sections, in a stable order.
    pub const SECTIONS: [&'static str; 5] =
        ["interface", "playback", "library", "metadata", "subtitles"];

    /// Reject values the rest of the application cannot handle.
    pub fn validate(&self) -> Result<()> {
        match self.problems().first() {
            Some(p) => Err(Error::InvalidSettings(p.message.into())),
            None => Ok(()),
        }
    }

    /// Every field whose value is out of range. The only place the ranges
    /// are written down: saving refuses these, and loading replaces them
    /// with their defaults.
    fn problems(&self) -> Vec<Problem> {
        let mut found = Vec::new();
        let mut check = |ok: bool, section, field, message| {
            if !ok {
                found.push(Problem {
                    section,
                    field,
                    message,
                });
            }
        };
        let p = &self.playback;
        check(
            p.cast_receiver_id.is_empty()
                || (p.cast_receiver_id.len() == 8
                    && p.cast_receiver_id.bytes().all(|c| c.is_ascii_hexdigit())),
            "playback",
            "cast_receiver_id",
            "use the eight hexadecimal characters of the registered Cast app ID",
        );
        check(
            (0.1..=8.0).contains(&p.default_speed),
            "playback",
            "default_speed",
            "playback speed must be between 0.1 and 8.0",
        );
        check(
            p.default_volume <= 150,
            "playback",
            "default_volume",
            "volume must be between 0 and 150",
        );
        check(
            p.seek_step_seconds > 0.0 && p.seek_step_seconds <= 3600.0,
            "playback",
            "seek_step_seconds",
            "the seek step must be more than 0 and at most 3600 seconds",
        );
        let percent = 0.0..=100.0;
        let (resume, watched) = (p.resume_threshold_percent, p.watched_threshold_percent);
        let thresholds = "thresholds are percentages (0-100)";
        check(
            percent.contains(&resume),
            "playback",
            "resume_threshold_percent",
            thresholds,
        );
        check(
            percent.contains(&watched),
            "playback",
            "watched_threshold_percent",
            thresholds,
        );
        if percent.contains(&resume) && percent.contains(&watched) {
            // Neither is wrong on its own, so both go back to their defaults.
            for field in ["resume_threshold_percent", "watched_threshold_percent"] {
                check(
                    resume < watched,
                    "playback",
                    field,
                    "the resume threshold must be below the watched threshold",
                );
            }
        }
        let n = self.library.network_rescan_minutes;
        check(
            n == 0 || (5..=1440).contains(&n),
            "library",
            "network_rescan_minutes",
            "network rescans run every 5 to 1440 minutes, or never (0)",
        );
        check(
            !self.metadata.language.trim().is_empty(),
            "metadata",
            "language",
            "the metadata language must not be empty",
        );
        check(
            self.subtitles.font_scale > 0.0 && self.subtitles.font_scale <= 10.0,
            "subtitles",
            "font_scale",
            "subtitle scale must be more than 0 and at most 10",
        );
        check(
            self.subtitles.position <= 100,
            "subtitles",
            "position",
            "subtitle position must be between 0 and 100",
        );
        check(
            self.subtitles.background_opacity <= 100,
            "subtitles",
            "background_opacity",
            "background opacity must be between 0 and 100",
        );
        for (field, value) in [
            ("color", &self.subtitles.color),
            ("border_color", &self.subtitles.border_color),
            ("background_color", &self.subtitles.background_color),
        ] {
            check(
                value.len() == 7
                    && value.starts_with('#')
                    && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit),
                "subtitles",
                field,
                "choose a colour in #RRGGBB format",
            );
        }
        found
    }

    /// Serialise one section to JSON.
    pub fn section_json(&self, section: &str) -> Option<serde_json::Value> {
        let value = match section {
            "interface" => serde_json::to_value(&self.interface),
            "playback" => serde_json::to_value(&self.playback),
            "library" => serde_json::to_value(&self.library),
            "metadata" => serde_json::to_value(&self.metadata),
            "subtitles" => serde_json::to_value(&self.subtitles),
            _ => return None,
        };
        value.ok()
    }

    /// Replace one section from JSON. Unknown sections are ignored so that a
    /// database written by a newer version still loads.
    pub fn apply_section(&mut self, section: &str, value: serde_json::Value) -> Result<()> {
        let bad = |e: serde_json::Error| Error::InvalidSettings(format!("{section}: {e}"));
        match section {
            "interface" => self.interface = serde_json::from_value(value).map_err(bad)?,
            "playback" => self.playback = serde_json::from_value(value).map_err(bad)?,
            "library" => self.library = serde_json::from_value(value).map_err(bad)?,
            "metadata" => self.metadata = serde_json::from_value(value).map_err(bad)?,
            "subtitles" => self.subtitles = serde_json::from_value(value).map_err(bad)?,
            _ => {}
        }
        Ok(())
    }

    /// Read stored sections, keeping everything that can be used: a field
    /// with the wrong type or a value out of range takes its default, and
    /// the fields around it are kept. Unknown sections and fields are
    /// ignored. Returns the settings, always valid, and what was replaced.
    pub fn load<'a>(
        sections: impl IntoIterator<Item = (&'a str, serde_json::Value)>,
    ) -> (Self, Vec<String>) {
        let mut settings = Self::default();
        let mut replaced = Vec::new();
        for (section, value) in sections {
            let Some(defaults) = settings.section_json(section) else {
                continue;
            };
            let serde_json::Value::Object(stored) = value else {
                replaced.push(format!("{section}: not an object"));
                continue;
            };
            let mut good = defaults;
            for (field, value) in stored {
                if good.get(&field).is_none() {
                    continue;
                }
                let mut with = good.clone();
                with[&field] = value;
                match settings.apply_section(section, with.clone()) {
                    Ok(()) => good = with,
                    Err(e) => replaced.push(format!("{section}.{field}: {e}")),
                }
            }
        }
        let defaults = Self::default();
        for p in settings.problems() {
            let mut section = settings.section_json(p.section).unwrap_or_default();
            section[p.field] = defaults.section_json(p.section).unwrap_or_default()[p.field].take();
            // A default always fits, so this cannot fail.
            let _ = settings.apply_section(p.section, section);
            replaced.push(format!("{}.{}: {}", p.section, p.field, p.message));
        }
        // One threshold can be fine by itself and still clash with the
        // default the other one just took.
        if settings.validate().is_err() {
            settings.playback.resume_threshold_percent = defaults.playback.resume_threshold_percent;
            settings.playback.watched_threshold_percent =
                defaults.playback.watched_threshold_percent;
        }
        (settings, replaced)
    }
}

/// A field with a value out of range.
struct Problem {
    section: &'static str,
    field: &'static str,
    message: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceSettings {
    pub theme: Theme,
    /// Enabled home screen rows. Unknown ids are ignored by the UI.
    pub home_sections: Vec<String>,
    /// All rows, including hidden ones. Empty for a pre-3.3 layout.
    pub home_order: Vec<String>,
    /// Poster size in the library grids.
    pub poster_size: PosterSize,
    pub reduce_motion: bool,
    /// Keep separate movie, series and anime tabs when browsing Streams.
    pub separate_stream_tabs: bool,
    /// Conceal pictures and summaries for unwatched episodes.
    pub hide_spoilers: bool,
    /// Delay until focus settles and never open a network video for a preview.
    pub tv_previews: bool,
    /// Publish this profile's eligible programmes to the Android TV launcher.
    pub tv_watch_next: bool,
    /// The language of the interface.
    pub language: UiLanguage,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            home_order: Vec::new(),
            home_sections: [
                "continue_watching",
                "recently_added_movies",
                "recently_added_shows",
                "recently_added",
                "recently_watched",
                "favorites",
            ]
            .map(String::from)
            .to_vec(),
            poster_size: PosterSize::Medium,
            reduce_motion: false,
            separate_stream_tabs: true,
            hide_spoilers: false,
            tv_previews: false,
            tv_watch_next: false,
            language: UiLanguage::En,
        }
    }
}

/// Languages the interface is translated into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    En,
    Sv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PosterSize {
    Small,
    Medium,
    Large,
}

/// Hardware decoding preference, mapped to mpv's `hwdec` option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HwDecode {
    /// Software decoding only.
    No,
    /// mpv's whitelist of backends known to be reliable (recommended).
    AutoSafe,
    /// Try every backend mpv knows, including ones that may misbehave.
    Auto,
}

impl HwDecode {
    pub fn as_mpv(self) -> &'static str {
        match self {
            Self::No => "no",
            Self::AutoSafe => "auto-safe",
            Self::Auto => "auto",
        }
    }
}

/// Where video is displayed. See ARCHITECTURE.md, "Video surface".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoSurfaceMode {
    /// A dedicated player window managed by mpv (works on every platform).
    Window,
    /// Render inside the main window (experimental on Windows and Linux).
    Embedded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    #[default]
    Original,
    Dialogue,
    Night,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    /// Empty uses Google's Default Media Receiver, as on previous releases.
    pub cast_receiver_id: String,
    pub audio_mode: AudioMode,
    /// Local Android TV playback only. Each feature also requires support
    /// from the currently attached output.
    pub tv_match_frame_rate: bool,
    pub tv_match_hdr: bool,
    pub tv_surround: bool,
    pub hardware_decoding: HwDecode,
    pub video_surface: VideoSurfaceMode,
    /// 0-150, as mpv accepts.
    pub default_volume: u32,
    pub default_speed: f64,
    /// Continue a streamed series after a natural end of playback.
    pub autoplay_stream_episodes: bool,
    /// Skip only intros with a known end time. Never use an estimated jump.
    pub auto_skip_intro: bool,
    /// Prepare one matching episode near the end of playback.
    pub preload_stream_episodes: bool,
    /// Resume from the stored position when it is past this share of the file.
    pub resume_threshold_percent: f64,
    /// Mark as watched once playback passes this share of the file.
    pub watched_threshold_percent: f64,
    /// Preferred audio languages (ISO 639 codes), most preferred first.
    pub audio_languages: Vec<String>,
    /// Seek step for the arrow keys, in seconds.
    pub seek_step_seconds: f64,
    /// Audio output device name as mpv reports it; `auto` lets mpv decide.
    pub audio_device: String,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            cast_receiver_id: String::new(),
            audio_mode: AudioMode::Original,
            tv_match_frame_rate: true,
            tv_match_hdr: true,
            tv_surround: true,
            hardware_decoding: HwDecode::AutoSafe,
            video_surface: VideoSurfaceMode::Window,
            default_volume: 100,
            default_speed: 1.0,
            autoplay_stream_episodes: true,
            auto_skip_intro: false,
            preload_stream_episodes: true,
            resume_threshold_percent: 2.0,
            watched_threshold_percent: 90.0,
            audio_languages: vec![],
            seek_step_seconds: 10.0,
            audio_device: "auto".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibrarySettings {
    /// Watch library folders and update the library when files change.
    pub watch_folders: bool,
    /// Scan all libraries once at start-up.
    pub scan_on_startup: bool,
    /// Generate thumbnails for videos without artwork.
    pub generate_thumbnails: bool,
    /// Rescan libraries with folders on network shares this often
    /// (minutes; 0 turns it off). Shares send no change notifications.
    pub network_rescan_minutes: u32,
}

impl Default for LibrarySettings {
    fn default() -> Self {
        Self {
            watch_folders: true,
            scan_on_startup: false,
            generate_thumbnails: true,
            network_rescan_minutes: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataSettings {
    /// Fetch metadata from online providers. Off means fully offline.
    pub online_lookup: bool,
    /// Preferred metadata language (BCP 47, e.g. `en-US`).
    pub language: String,
    /// TMDB API read access token (v4) or API key (v3). Optional.
    pub tmdb_api_key: Option<String>,
    pub enabled_providers: Vec<String>,
}

impl Default for MetadataSettings {
    fn default() -> Self {
        Self {
            online_lookup: true,
            language: "en-US".into(),
            tmdb_api_key: None,
            enabled_providers: vec!["tmdb".into(), "tvmaze".into(), "musicbrainz".into()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleSettings {
    /// None searches all running providers. Some([]) keeps search local.
    pub providers: Option<Vec<String>>,
    /// Optional user-configured LibreTranslate endpoint. Never includes a key.
    pub translation_endpoint: String,
    /// Preferred subtitle languages (ISO 639 codes), most preferred first.
    pub languages: Vec<String>,
    /// Pick a subtitle track automatically when the audio is not in a preferred language.
    pub auto_select: bool,
    pub font_scale: f64,
    pub font: String,
    pub color: String,
    pub border_color: String,
    pub background_color: String,
    /// Opacity and primary baseline are percentages. The second language
    /// uses the opposite edge so the two rows do not overlap.
    pub background_opacity: u8,
    pub position: u8,
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            providers: None,
            translation_endpoint: String::new(),
            languages: vec![],
            auto_select: true,
            font_scale: 1.0,
            font: "sans-serif".into(),
            color: "#FFFFFF".into(),
            border_color: "#000000".into(),
            background_color: "#000000".into(),
            background_opacity: 0,
            position: 100,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        AppSettings::default().validate().unwrap();
    }

    #[test]
    fn sections_round_trip() {
        let mut s = AppSettings::default();
        s.interface.separate_stream_tabs = false;
        s.interface.home_order = vec!["next_up".into(), "featured".into()];
        s.interface.hide_spoilers = true;
        s.interface.tv_previews = true;
        s.interface.tv_watch_next = true;
        s.playback.auto_skip_intro = true;
        s.interface.home_sections = vec!["next_up".into()];
        s.playback.default_volume = 80;
        let mut copy = AppSettings::default();
        for section in AppSettings::SECTIONS {
            copy.apply_section(section, s.section_json(section).unwrap())
                .unwrap();
        }
        assert_eq!(copy, s);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let mut s = AppSettings::default();
        s.apply_section("interface", serde_json::json!({ "theme": "light" }))
            .unwrap();
        assert!(s.interface.separate_stream_tabs);
        assert!(s.interface.home_order.is_empty());
        assert!(!s.interface.hide_spoilers);
        assert!(!s.interface.tv_previews);
        assert!(!s.interface.tv_watch_next);
        s.apply_section("playback", serde_json::json!({ "default_volume": 50 }))
            .unwrap();
        assert_eq!(s.playback.default_volume, 50);
        assert!(!s.playback.auto_skip_intro);
        assert_eq!(s.playback.hardware_decoding, HwDecode::AutoSafe);
    }

    #[test]
    fn the_interface_language_is_english_until_chosen() {
        let mut s = AppSettings::default();
        // Saved before the setting existed.
        s.apply_section("interface", serde_json::json!({ "theme": "light" }))
            .unwrap();
        assert_eq!(s.interface.language, UiLanguage::En);
        s.apply_section("interface", serde_json::json!({ "language": "sv" }))
            .unwrap();
        assert_eq!(s.interface.language, UiLanguage::Sv);
        assert!(
            s.apply_section("interface", serde_json::json!({ "language": "xx" }))
                .is_err()
        );
    }

    #[test]
    fn rejects_bad_values() {
        let mut n = AppSettings::default();
        n.library.network_rescan_minutes = 2;
        assert!(n.validate().is_err());
        n.library.network_rescan_minutes = 0;
        n.validate().unwrap();
        let mut s = AppSettings::default();
        s.playback.default_speed = 20.0;
        assert!(s.validate().is_err());
    }

    #[test]
    fn a_bad_field_takes_its_default_and_the_rest_is_kept() {
        use serde_json::json;
        // (section, bad field, its stored value)
        for (section, field, bad) in [
            ("playback", "default_volume", json!(1000)),
            ("playback", "default_volume", json!(-5)),
            ("playback", "default_volume", json!("loud")),
            ("playback", "default_speed", json!(-1)),
            ("playback", "default_speed", json!(null)),
            ("playback", "seek_step_seconds", json!(0)),
            ("playback", "hardware_decoding", json!("magic")),
            ("playback", "watched_threshold_percent", json!(140)),
            ("playback", "audio_languages", json!("sv")),
            ("playback", "audio_mode", json!("arbitrary-filter")),
            ("interface", "language", json!("")),
            ("interface", "language", json!("xx")),
            ("interface", "theme", json!(3)),
            ("library", "network_rescan_minutes", json!(2)),
            ("library", "watch_folders", json!("yes")),
            ("metadata", "language", json!("")),
            ("metadata", "language", json!("  ")),
            ("subtitles", "font_scale", json!(0)),
            ("subtitles", "position", json!(101)),
            ("subtitles", "background_opacity", json!(255)),
            ("subtitles", "background_color", json!("#12q456")),
        ] {
            // Every other field, in every section, has a value of its own.
            let mut mine = AppSettings::default();
            mine.interface.theme = Theme::Light;
            mine.interface.language = UiLanguage::Sv;
            mine.interface.reduce_motion = true;
            mine.playback.default_volume = 60;
            mine.playback.default_speed = 1.5;
            mine.playback.hardware_decoding = HwDecode::No;
            mine.playback.audio_languages = vec!["swe".into()];
            mine.playback.seek_step_seconds = 5.0;
            mine.playback.watched_threshold_percent = 80.0;
            mine.library.watch_folders = false;
            mine.library.network_rescan_minutes = 30;
            mine.metadata.language = "sv-SE".into();
            mine.metadata.tmdb_api_key = Some("k".into());
            mine.subtitles.font_scale = 1.4;
            mine.validate().unwrap();
            let stored = AppSettings::SECTIONS.map(|s| {
                let mut value = mine.section_json(s).unwrap();
                value["from_a_newer_version"] = json!({ "a": 1 });
                if s == section {
                    value[field] = bad.clone();
                }
                (s, value)
            });

            let (loaded, replaced) = AppSettings::load(stored);
            let mut expected = mine.section_json(section).unwrap();
            expected[field] = AppSettings::default().section_json(section).unwrap()[field].clone();
            mine.apply_section(section, expected).unwrap();
            assert_eq!(loaded, mine, "{section}.{field} = {bad}");
            assert_eq!(replaced.len(), 1, "{replaced:?}");
            assert!(replaced[0].starts_with(&format!("{section}.{field}: ")));
            loaded.validate().unwrap();
        }
    }

    #[test]
    fn loading_always_gives_valid_settings() {
        use serde_json::json;
        // The thresholds are only wrong together.
        let (s, replaced) = AppSettings::load([(
            "playback",
            json!({ "resume_threshold_percent": 50, "watched_threshold_percent": 40, "default_volume": 60 }),
        )]);
        assert_eq!(s.playback.resume_threshold_percent, 2.0);
        assert_eq!(s.playback.watched_threshold_percent, 90.0);
        assert_eq!(s.playback.default_volume, 60);
        assert_eq!(replaced.len(), 2);
        // Fine alone, but above the default the other one takes.
        let (s, _) = AppSettings::load([(
            "playback",
            json!({ "resume_threshold_percent": 95, "watched_threshold_percent": 400 }),
        )]);
        s.validate().unwrap();
        // High but consistent: kept.
        let (s, replaced) = AppSettings::load([(
            "playback",
            json!({ "resume_threshold_percent": 95, "watched_threshold_percent": 97 }),
        )]);
        assert_eq!(s.playback.resume_threshold_percent, 95.0);
        assert!(replaced.is_empty(), "{replaced:?}");
        // Not even objects, and a section nobody knows.
        let (s, _) = AppSettings::load([
            ("playback", json!([1, 2])),
            ("metadata", json!(null)),
            ("holograms", json!({ "on": true })),
        ]);
        assert_eq!(s, AppSettings::default());
    }
}
