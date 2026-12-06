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
        let p = &self.playback;
        if !(0.1..=8.0).contains(&p.default_speed) {
            return Err(Error::InvalidSettings(
                "playback speed must be between 0.1 and 8.0".into(),
            ));
        }
        if p.default_volume > 150 {
            return Err(Error::InvalidSettings(
                "volume must be between 0 and 150".into(),
            ));
        }
        if !(0.0..=100.0).contains(&p.resume_threshold_percent)
            || !(0.0..=100.0).contains(&p.watched_threshold_percent)
        {
            return Err(Error::InvalidSettings(
                "thresholds are percentages (0-100)".into(),
            ));
        }
        if p.resume_threshold_percent >= p.watched_threshold_percent {
            return Err(Error::InvalidSettings(
                "the resume threshold must be below the watched threshold".into(),
            ));
        }
        let n = self.library.network_rescan_minutes;
        if n != 0 && !(5..=1440).contains(&n) {
            return Err(Error::InvalidSettings(
                "network rescans run every 5 to 1440 minutes, or never (0)".into(),
            ));
        }
        if self.subtitles.font_scale <= 0.0 {
            return Err(Error::InvalidSettings(
                "subtitle scale must be positive".into(),
            ));
        }
        Ok(())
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
    /// Home screen rows, in display order. Unknown ids are ignored by the UI.
    pub home_sections: Vec<String>,
    /// Poster size in the library grids.
    pub poster_size: PosterSize,
    pub reduce_motion: bool,
    /// The language of the interface.
    pub language: UiLanguage,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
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
    /// Render inside the main window (experimental; Windows only for now).
    Embedded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub hardware_decoding: HwDecode,
    pub video_surface: VideoSurfaceMode,
    /// 0-150, as mpv accepts.
    pub default_volume: u32,
    pub default_speed: f64,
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
            hardware_decoding: HwDecode::AutoSafe,
            video_surface: VideoSurfaceMode::Window,
            default_volume: 100,
            default_speed: 1.0,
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
    /// Preferred subtitle languages (ISO 639 codes), most preferred first.
    pub languages: Vec<String>,
    /// Pick a subtitle track automatically when the audio is not in a preferred language.
    pub auto_select: bool,
    pub font_scale: f64,
    pub font: String,
    pub color: String,
    pub border_color: String,
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            languages: vec![],
            auto_select: true,
            font_scale: 1.0,
            font: "sans-serif".into(),
            color: "#FFFFFF".into(),
            border_color: "#000000".into(),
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
        s.apply_section("playback", serde_json::json!({ "default_volume": 50 }))
            .unwrap();
        assert_eq!(s.playback.default_volume, 50);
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
}
