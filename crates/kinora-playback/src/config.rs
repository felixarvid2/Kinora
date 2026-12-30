use std::path::PathBuf;

use kinora_core::settings::{AppSettings, AudioMode, HwDecode, SubtitleSettings};

/// Where decoded video is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSurface {
    /// mpv opens and manages its own top-level window, with mpv's on-screen
    /// controller. Works everywhere, including Wayland.
    OwnWindow,
    /// mpv renders into an existing native window (HWND on Windows, X11
    /// window id on Linux) via the `wid` option.
    Embedded(i64),
    /// Render to a native GTK overlay. Wayland has no foreign window IDs.
    #[cfg(target_os = "linux")]
    Wayland,
    /// Android: the video waits for a surface, which comes and goes with the
    /// app ([`crate::Player::attach_surface`]).
    Attached,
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
    pub background_color: String,
    pub background_opacity: u8,
    pub position: u8,
}

impl From<&SubtitleSettings> for SubtitleStyle {
    fn from(s: &SubtitleSettings) -> Self {
        Self {
            scale: s.font_scale,
            font: s.font.clone(),
            color: s.color.clone(),
            border_color: s.border_color.clone(),
            background_color: s.background_color.clone(),
            background_opacity: s.background_opacity,
            position: s.position,
        }
    }
}

impl SubtitleStyle {
    pub(crate) fn options(&self) -> Vec<(&'static str, String)> {
        let alpha = (u16::from(self.background_opacity.min(100)) * 255 + 50) / 100;
        let rgb = self.background_color.strip_prefix('#').unwrap_or("000000");
        let customised = self != &Self::from(&SubtitleSettings::default());
        vec![
            ("sub-scale", self.scale.to_string()),
            ("sub-font", self.font.clone()),
            ("sub-color", self.color.clone()),
            ("sub-border-color", self.border_color.clone()),
            ("sub-pos", self.position.to_string()),
            (
                "secondary-sub-pos",
                if self.position < 50 { "100" } else { "0" }.into(),
            ),
            ("sub-back-color", format!("#{alpha:02X}{rgb}")),
            (
                "sub-border-style",
                if alpha == 0 {
                    "outline-and-shadow"
                } else {
                    "background-box"
                }
                .into(),
            ),
            (
                "sub-ass-override",
                if customised { "force" } else { "scale" }.into(),
            ),
        ]
    }
}

/// Only fixed graphs reach libavfilter. The Android libmpv package is
/// compiled without audio filters and uses native session effects instead.
pub(crate) fn audio_filter(mode: AudioMode) -> &'static str {
    match mode {
        AudioMode::Original => "",
        AudioMode::Dialogue => {
            "lavfi=[highpass=f=85,equalizer=f=2500:t=o:w=1.5:g=4,alimiter=limit=0.93:level=false:latency=true]"
        }
        AudioMode::Night => {
            "lavfi=[highpass=f=70,acompressor=threshold=0.10:ratio=5:attack=8:release=250:makeup=1.6,alimiter=limit=0.70:level=false:latency=true]"
        }
    }
}

/// Everything fixed at player creation time.
#[derive(Debug, Clone)]
pub struct PlayerConfig {
    pub surface: VideoSurface,
    pub hwdec: HwDecode,
    pub volume: u32,
    pub speed: f64,
    pub audio_device: String,
    pub audio_mode: AudioMode,
    pub tv: Option<crate::tv::Capabilities>,
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_auto_select: bool,
    pub subtitle_style: SubtitleStyle,
    pub screenshot_dir: PathBuf,
    /// Override mpv's audio output (`null` in tests).
    pub audio_output: Option<String>,
    /// Write screenshots without mpv's image encoder (`frame.rs`).
    pub own_screenshots: bool,
}

/// Audio outputs to try, in order, ending with `null` so a machine without
/// a working sound server still plays video (silently) instead of failing.
///
/// mpv's own fallback list includes SDL audio. In a session without
/// PipeWire, PulseAudio or ALSA devices, SDL initialises GLX on a second X
/// connection; when that connection fails, GTK's X I/O error handler ends
/// the whole app with exit(1). Found by the real-app E2E test, where the
/// second file played after a stop took Kinora down.
pub fn default_audio_outputs() -> Option<&'static str> {
    if cfg!(target_os = "linux") {
        Some("pipewire,pulse,alsa,null")
    } else if cfg!(target_os = "macos") {
        Some("coreaudio,avfoundation,null")
    } else if cfg!(windows) {
        Some("wasapi,null")
    } else {
        None
    }
}

/// For [`VideoSurface::Attached`]. No video output until there is a surface;
/// the app draws the controls; a phone has less memory to read ahead into.
const ANDROID: &[(&str, &str)] = &[
    ("vo", "null"),
    ("gpu-context", "android"),
    ("opengl-es", "yes"),
    ("ao", "audiotrack,opensles"),
    // A cover is not a film: music goes on with the screen off.
    ("audio-display", "no"),
    ("osc", "no"),
    ("input-default-bindings", "no"),
    ("demuxer-max-bytes", "64MiB"),
    ("demuxer-max-back-bytes", "32MiB"),
];

/// What mpv's `hwdec` is set to. On Android both names mean the phone's own
/// decoders. FFmpeg waits without an end for a decoder that has neither room
/// for data nor a picture to give. Shown straight from the decoder
/// ("mediacodec"), each picture mpv keeps is one the decoder lacks, so that
/// can happen to it; the copy gives each back at once. See also
/// [`crate::Player::hide_video`].
pub fn hwdec_option(surface: &VideoSurface, hwdec: HwDecode) -> &'static str {
    match (surface, hwdec) {
        (VideoSurface::Attached, HwDecode::AutoSafe) => "mediacodec-copy",
        (VideoSurface::Attached, HwDecode::Auto) => "mediacodec,mediacodec-copy",
        _ => hwdec.as_mpv(),
    }
}

/// Video outputs to try: mpv's own order without SDL. Names a build lacks
/// are skipped with a warning.
pub fn default_video_outputs() -> Option<&'static str> {
    cfg!(target_os = "linux").then_some("gpu,gpu-next,vdpau,wlshm,xv,dmabuf-wayland,vaapi,x11,null")
}

/// The GPU context for the session we run in, so mpv never auto-probes.
///
/// Auto-probing tries the DRM context when no hardware renderer is found
/// (virtual machines, remote desktops). Its teardown in mpv 0.37 calls
/// `close(0)` dozens of times; once fd 0 is free, a later X11 connection
/// lands on it and gets closed underneath mpv, and GTK's X I/O error
/// handler then ends Kinora with exit(1). Naming the context also lets the
/// GPU output use a software renderer instead of falling back to SDL.
/// Found by the real-app E2E test (second file after a stop).
pub fn gpu_context_for(
    surface: &VideoSurface,
    wayland_display: Option<&str>,
    x_display: Option<&str>,
) -> Option<&'static str> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let set = |v: Option<&str>| v.is_some_and(|v| !v.is_empty());
    match surface {
        VideoSurface::Headless | VideoSurface::Attached => None,
        #[cfg(target_os = "linux")]
        VideoSurface::Wayland => None,
        // A window id is an X11 window.
        VideoSurface::Embedded(_) => Some("x11egl"),
        VideoSurface::OwnWindow if set(wayland_display) => Some("wayland"),
        VideoSurface::OwnWindow if set(x_display) => Some("x11egl"),
        VideoSurface::OwnWindow => None,
    }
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
            audio_mode: p.audio_mode,
            tv: None,
            audio_languages: p.audio_languages.clone(),
            subtitle_languages: s.languages.clone(),
            subtitle_auto_select: s.auto_select,
            subtitle_style: s.into(),
            screenshot_dir,
            audio_output: default_audio_outputs().map(String::from),
            own_screenshots: cfg!(target_os = "android"),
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
            ("hwdec", hwdec_option(&self.surface, self.hwdec).into()),
            ("volume", self.volume.to_string()),
            ("volume-max", "150".into()),
            ("speed", self.speed.to_string()),
            ("audio-device", self.audio_device.clone()),
            ("sub-auto", "fuzzy".into()),
            ("audio-file-auto", "no".into()),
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
        o.extend(self.subtitle_style.options());
        if self.surface != VideoSurface::Attached && self.audio_mode != AudioMode::Original {
            o.push(("af", audio_filter(self.audio_mode).into()));
        }
        #[cfg(target_os = "android")]
        if let Some(id) = std::env::var("KINORA_AUDIO_SESSION")
            .ok()
            .and_then(|id| id.parse::<i32>().ok())
            .filter(|id| *id > 0)
        {
            o.push(("audiotrack-session-id", id.to_string()));
        }
        if !self.audio_languages.is_empty() {
            o.push(("alang", self.audio_languages.join(",")));
        }
        if !self.subtitle_languages.is_empty() {
            o.push((
                "slang",
                crate::subtitles::subtitle_tags(&self.subtitle_languages),
            ));
        }
        if !self.subtitle_auto_select {
            o.push(("sid", "no".into()));
        }
        if let Some(ao) = &self.audio_output {
            o.push(("ao", ao.clone()));
        }
        if matches!(
            self.surface,
            VideoSurface::OwnWindow | VideoSurface::Embedded(_) | VideoSurface::Attached
        ) && let Some(vo) = default_video_outputs()
        {
            o.push(("vo", vo.into()));
        }
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let x11 = std::env::var("DISPLAY").ok();
        if let Some(ctx) = gpu_context_for(&self.surface, wayland.as_deref(), x11.as_deref()) {
            o.push(("gpu-context", ctx.into()));
        }
        match self.surface {
            VideoSurface::OwnWindow => {
                #[cfg(target_os = "linux")]
                if wayland.is_some()
                    && let Ok(id) = std::env::var("FLATPAK_ID")
                {
                    o.push(("wayland-app-id", id));
                }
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
            #[cfg(target_os = "linux")]
            VideoSurface::Wayland => {
                o.extend([("vo", "libmpv".into()), ("osc", "no".into())]);
            }
            VideoSurface::Attached => {
                o.extend(ANDROID.iter().map(|(k, v)| (*k, v.to_string())));
                if let Some(tv) = self.tv {
                    o.push(("audio-channels", tv.layout().into()));
                    if tv.hdr() {
                        o.push(("egl-output-format", "rgb10_a2".into()));
                    }
                }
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
    fn one_choice_matches_all_subtitle_tags_in_preference_order() {
        let mut settings = AppSettings::default();
        settings.subtitles.languages = ["sv", "ENG", "swe", "ger", "pt_BR", "en-GB"]
            .map(String::from)
            .into();
        let options =
            PlayerConfig::from_settings(&settings, VideoSurface::OwnWindow, "/tmp".into())
                .mpv_options();
        assert_eq!(
            value(&options, "slang"),
            Some("sv,swe,en,eng,de,deu,ger,pt-BR,pob,pb,por-BR,en-GB")
        );
    }

    #[test]
    fn sdl_audio_is_never_tried() {
        let o = PlayerConfig::from_settings(
            &AppSettings::default(),
            VideoSurface::OwnWindow,
            "/tmp".into(),
        )
        .mpv_options();
        if let Some(ao) = value(&o, "ao") {
            assert!(!ao.contains("sdl"), "{ao}");
            assert!(ao.ends_with("null"), "{ao}");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn gpu_context_follows_the_session() {
        let own = VideoSurface::OwnWindow;
        assert_eq!(
            gpu_context_for(&own, Some("wayland-0"), Some(":0")),
            Some("wayland")
        );
        assert_eq!(gpu_context_for(&own, Some(""), Some(":0")), Some("x11egl"));
        assert_eq!(gpu_context_for(&own, None, None), None);
        assert_eq!(
            gpu_context_for(&VideoSurface::Embedded(7), Some("wayland-0"), None),
            Some("x11egl")
        );
        assert_eq!(
            gpu_context_for(&VideoSurface::Headless, None, Some(":0")),
            None
        );
    }

    #[test]
    fn on_android_the_video_waits_for_a_surface() {
        let mut c = PlayerConfig::from_settings(
            &AppSettings::default(),
            VideoSurface::Attached,
            "/tmp".into(),
        );
        // mpv takes the last value given.
        let last = |c: &PlayerConfig, key: &str| {
            let o = c.mpv_options();
            o.iter().rfind(|(k, _)| *k == key).map(|(_, v)| v.clone())
        };
        assert_eq!(last(&c, "vo").as_deref(), Some("null"));
        assert_eq!(last(&c, "hwdec").as_deref(), Some("mediacodec-copy"));
        c.hwdec = HwDecode::Auto;
        assert_eq!(
            last(&c, "hwdec").as_deref(),
            Some("mediacodec,mediacodec-copy")
        );
        c.hwdec = HwDecode::No;
        assert_eq!(last(&c, "hwdec").as_deref(), Some("no"));
    }

    #[test]
    fn headless_has_no_outputs() {
        let o = PlayerConfig::headless("/tmp".into()).mpv_options();
        assert_eq!(value(&o, "vo"), Some("null"));
        assert_eq!(value(&o, "ao"), Some("null"));
    }
}
