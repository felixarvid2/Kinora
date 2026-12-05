use std::path::PathBuf;

use kinora_core::settings::{AppSettings, HwDecode};

/// Where decoded video is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSurface {
    /// mpv opens and manages its own top-level window, with mpv's on-screen
    /// controller. Works everywhere, including Wayland.
    OwnWindow,
    /// mpv renders into an existing native window (HWND on Windows, X11
    /// window id on Linux) via the `wid` option.
    Embedded(i64),
    /// No video output at all (audio-only playback, tests, headless use).
    Headless,
}

/// Subtitle appearance, mapped to mpv's `sub-*` options.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleStyle {
    pub scale: f64,
    pub font: String,
    pub color: String,
    pub border_color: String,
}

/// Everything fixed at player creation time.
#[derive(Debug, Clone)]
pub struct PlayerConfig {
    pub surface: VideoSurface,
    pub hwdec: HwDecode,
    pub volume: u32,
    pub speed: f64,
    pub audio_device: String,
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_auto_select: bool,
    pub subtitle_style: SubtitleStyle,
    pub screenshot_dir: PathBuf,
    /// Override mpv's audio output (`null` in tests).
    pub audio_output: Option<String>,
}

impl PlayerConfig {
    /// Build a configuration from user settings.
    pub fn from_settings(
        settings: &AppSettings,
        surface: VideoSurface,
        screenshot_dir: PathBuf,
    ) -> Self {
        let p = &settings.playback;
        let s = &settings.subtitles;
        Self {
            surface,
            hwdec: p.hardware_decoding,
            volume: p.default_volume,
            speed: p.default_speed,
            audio_device: p.audio_device.clone(),
            audio_languages: p.audio_languages.clone(),
            subtitle_languages: s.languages.clone(),
            subtitle_auto_select: s.auto_select,
            subtitle_style: SubtitleStyle {
                scale: s.font_scale,
                font: s.font.clone(),
                color: s.color.clone(),
                border_color: s.border_color.clone(),
            },
            screenshot_dir,
            audio_output: None,
        }
    }

    /// A configuration with no audio or video output, for tests.
    pub fn headless(screenshot_dir: PathBuf) -> Self {
        let mut c = Self::from_settings(
            &AppSettings::default(),
            VideoSurface::Headless,
            screenshot_dir,
        );
        c.audio_output = Some("null".into());
        c.hwdec = HwDecode::No;
        c
    }

    /// mpv options as `(name, value)` pairs, applied before initialisation.
    pub(crate) fn mpv_options(&self) -> Vec<(&'static str, String)> {
        let mut o: Vec<(&'static str, String)> = vec![
            // Stay alive between files instead of quitting.
            ("idle", "yes".into()),
            ("keep-open", "no".into()),
            ("hwdec", self.hwdec.as_mpv().into()),
            ("volume", self.volume.to_string()),
            ("volume-max", "150".into()),
            ("speed", self.speed.to_string()),
            ("audio-device", self.audio_device.clone()),
            ("sub-auto", "fuzzy".into()),
            ("audio-file-auto", "no".into()),
            ("sub-scale", self.subtitle_style.scale.to_string()),
            ("sub-font", self.subtitle_style.font.clone()),
            ("sub-color", self.subtitle_style.color.clone()),
            ("sub-border-color", self.subtitle_style.border_color.clone()),
            (
                "screenshot-directory",
                self.screenshot_dir.display().to_string(),
            ),
            ("screenshot-template", "kinora-%F-%wH.%wM.%wS".into()),
            ("screenshot-format", "png".into()),
            // Network streams: a sensible cache and reconnects for HTTP.
            ("cache", "auto".into()),
            ("demuxer-max-bytes", "150MiB".into()),
            (
                "stream-lavf-o",
                "reconnect=1,reconnect_streamed=1,reconnect_delay_max=5".into(),
            ),
            ("ytdl", "no".into()),
            ("title", "${media-title} · Kinora".into()),
        ];
        if !self.audio_languages.is_empty() {
            o.push(("alang", self.audio_languages.join(",")));
        }
        if !self.subtitle_languages.is_empty() {
            o.push(("slang", self.subtitle_languages.join(",")));
        }
        if !self.subtitle_auto_select {
            o.push(("sid", "no".into()));
        }
        if let Some(ao) = &self.audio_output {
            o.push(("ao", ao.clone()));
        }
        match self.surface {
            VideoSurface::OwnWindow => {
                o.extend([
                    ("osc", "yes".into()),
                    ("input-default-bindings", "yes".into()),
                    ("input-vo-keyboard", "yes".into()),
                    ("force-window", "no".into()),
                ]);
            }
            VideoSurface::Embedded(wid) => {
                o.extend([
                    ("wid", wid.to_string()),
                    // The app draws its own controls over the video.
                    ("osc", "no".into()),
                    ("input-default-bindings", "no".into()),
                    ("input-vo-keyboard", "no".into()),
                    ("input-cursor", "no".into()),
                    ("cursor-autohide", "no".into()),
                ]);
            }
            VideoSurface::Headless => {
                o.extend([("vo", "null".into()), ("osc", "no".into())]);
            }
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(opts: &'a [(&'static str, String)], key: &str) -> Option<&'a str> {
        opts.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn options_follow_settings() {
        let mut settings = AppSettings::default();
        settings.playback.hardware_decoding = HwDecode::No;
        settings.playback.audio_languages = vec!["sv".into(), "en".into()];
        settings.subtitles.auto_select = false;
        let c = PlayerConfig::from_settings(&settings, VideoSurface::Embedded(42), "/tmp".into());
        let o = c.mpv_options();
        assert_eq!(value(&o, "hwdec"), Some("no"));
        assert_eq!(value(&o, "alang"), Some("sv,en"));
        assert_eq!(value(&o, "sid"), Some("no"));
        assert_eq!(value(&o, "wid"), Some("42"));
        assert_eq!(value(&o, "osc"), Some("no"));
    }

    #[test]
    fn headless_has_no_outputs() {
        let o = PlayerConfig::headless("/tmp".into()).mpv_options();
        assert_eq!(value(&o, "vo"), Some("null"));
        assert_eq!(value(&o, "ao"), Some("null"));
    }
}
