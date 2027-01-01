use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kinora_core::settings::HwDecode;
use libmpv2::{Format, Mpv, SetData};

use crate::config::hwdec_option;
use crate::error::describe;
use crate::events::{self, RawEvent, Value};
use crate::state::{
    EndReason, PlaybackSnapshot, PlayerEvent, parse_audio_devices, parse_chapters, parse_tracks,
};
use crate::{PlaybackError, PlaybackResult, PlayerConfig, VideoSurface};

/// How often state updates are sent while only the position changes.
const STATE_INTERVAL: Duration = Duration::from_millis(100);

/// A frame step older than this is left as it is.
const STEP_EXPIRES: Duration = Duration::from_secs(10);

/// Per-file choices applied when a file is loaded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadOptions {
    /// Start position in seconds.
    pub start: Option<f64>,
    /// Compare the actual runtime against the original before allowing playback.
    pub resume_duration: Option<f64>,
    pub resume_chapters: Vec<f64>,
    pub edition_changed: bool,
    pub paused: bool,
    /// mpv track ids to select; `Some(None)` turns the track type off.
    pub audio_track: Option<Option<i64>>,
    pub subtitle_track: Option<Option<i64>>,
    /// Resolve after adding external tracks. An explicit off choice wins.
    pub subtitle_choice: Option<crate::SubtitleChoice>,
    pub subtitle_delay: f64,
    pub audio_delay: f64,
    /// Subtitle files to add to this file.
    pub external_subtitles: Vec<String>,
    /// What mpv actually opens, when it differs from the location (a
    /// network file served by the local proxy). Events and snapshots keep
    /// reporting the location, so resume points and history use it.
    pub stream_url: Option<String>,
    /// The title to show and record instead of the one mpv finds (a DLNA
    /// file's URL says nothing about it).
    pub title: Option<String>,
    /// Extra HTTP headers for this file only (`Name: value`). Cleared for
    /// the next file. Never put a secret here: FFmpeg sends these headers
    /// to every host a redirect or playlist names (Kinora servers' tokens
    /// go through `kinora_network::ServerProxy` instead).
    pub http_headers: Vec<String>,
    /// Report positions from the stream's own timestamps instead of
    /// counting from its first frame: an HLS stream a server started
    /// part-way through a film then says where in the film it is.
    pub absolute_time: bool,
    /// The length to report when the stream knows only part of it (an HLS
    /// stream still being encoded).
    pub duration: Option<f64>,
}

/// Picture adjustments and simple video filters.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoAdjustments {
    /// -100..=100 each; 0 is neutral.
    pub brightness: i64,
    pub contrast: i64,
    pub saturation: i64,
    pub gamma: i64,
    pub hue: i64,
    pub deinterlace: bool,
    /// Clockwise rotation in degrees: 0, 90, 180 or 270.
    pub rotate: i64,
    pub flip_horizontal: bool,
}

struct Pending {
    location: String,
    options: LoadOptions,
}

struct Shared {
    /// The length mpv itself reports for the current file (for a stream
    /// still being encoded, the part encoded so far), whatever length
    /// `LoadOptions::duration` shows instead.
    stream_length: Mutex<Option<f64>>,
    stop: AtomicBool,
    alive: AtomicBool,
    snapshot: Mutex<PlaybackSnapshot>,
    queue: Mutex<VecDeque<Pending>>,
    /// The frame step mpv is carrying out; see [`Player::frame_step`].
    step: Mutex<Option<Step>>,
    /// The video track that was let go of; see [`Player::hide_video`].
    hidden: Mutex<Option<Hidden>>,
}

struct Hidden {
    location: Option<String>,
    /// mpv's `vid`: a track number or `auto`.
    vid: String,
}

struct Step {
    asked: Instant,
    /// How many frames were asked for since the last pause.
    frames: u32,
    /// How often the position has changed since.
    moved: u32,
    /// mpv has started playback for it, so the next pause is its end.
    ran: bool,
}

/// A libmpv player instance. All methods are thread-safe.
pub struct Player {
    #[cfg(target_os = "linux")]
    renderer: Option<Arc<Mutex<crate::Renderer>>>,
    mpv: Arc<Mpv>,
    shared: Arc<Shared>,
    surface: VideoSurface,
    screenshot_dir: PathBuf,
    own_screenshots: bool,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// The UI must not keep an old player running after a surface change.
    #[cfg(target_os = "linux")]
    pub fn renderer(&self) -> Option<std::sync::Weak<Mutex<crate::Renderer>>> {
        self.renderer.as_ref().map(Arc::downgrade)
    }

    /// Create a player. `sink` receives every [`PlayerEvent`] on the
    /// player's event thread; it must not block for long.
    pub fn new(
        config: PlayerConfig,
        sink: impl Fn(PlayerEvent) + Send + 'static,
    ) -> PlaybackResult<Self> {
        let options = config.mpv_options();
        let mpv = Mpv::with_initializer(|init| {
            for (name, value) in &options {
                if let Err(e) = init.set_option(name, value.as_str()) {
                    // An option a given mpv build lacks must not stop playback.
                    tracing::warn!(option = name, %value, error = %describe(&e), "mpv ignored an option");
                }
            }
            Ok(())
        })
        .map_err(|e| PlaybackError::Init(describe(&e)))?;

        if config.surface == VideoSurface::OwnWindow {
            // Closing mpv's window or pressing q must stop playback, not shut
            // the player core down.
            for key in ["q", "Q", "CLOSE_WIN"] {
                let _ = mpv.command("keybind", &[key, "stop"]);
            }
        }

        for (name, format) in OBSERVED {
            mpv.observe_property(name, *format, 0)
                .map_err(|e| PlaybackError::Init(describe(&e)))?;
        }

        // Phones differ in decoders and graphics, and nobody sees a terminal.
        if matches!(config.surface, VideoSurface::Attached) {
            events::request_log(&mpv);
        }

        let mpv = Arc::new(mpv);
        #[cfg(target_os = "linux")]
        let renderer = if config.surface == VideoSurface::Wayland {
            Some(Arc::new(Mutex::new(crate::Renderer::new(mpv.clone())?)))
        } else {
            None
        };
        let shared = Arc::new(Shared {
            stream_length: Mutex::new(None),
            stop: AtomicBool::new(false),
            alive: AtomicBool::new(true),
            snapshot: Mutex::new(PlaybackSnapshot {
                idle: true,
                volume: config.volume as f64,
                speed: config.speed,
                aspect_override: "no".into(),
                audio_device: config.audio_device.clone(),
                ..Default::default()
            }),
            queue: Mutex::new(VecDeque::new()),
            step: Mutex::new(None),
            hidden: Mutex::new(None),
        });
        let thread = std::thread::Builder::new()
            .name("mpv-events".into())
            .spawn({
                let mpv = Arc::clone(&mpv);
                let shared = Arc::clone(&shared);
                move || event_loop(&mpv, &shared, &sink)
            })
            .map_err(|e| PlaybackError::Init(e.to_string()))?;

        tracing::info!(surface = ?config.surface, hwdec = hwdec_option(&config.surface, config.hwdec), "mpv player created");
        Ok(Self {
            #[cfg(target_os = "linux")]
            renderer,
            mpv,
            shared,
            surface: config.surface,
            screenshot_dir: config.screenshot_dir,
            own_screenshots: config.own_screenshots,
            thread: Some(thread),
        })
    }

    pub fn surface(&self) -> VideoSurface {
        self.surface
    }

    /// False once the mpv core has shut down; create a new player then.
    pub fn is_alive(&self) -> bool {
        self.shared.alive.load(Ordering::Acquire)
    }

    /// The length mpv reports for the current file itself; for a stream
    /// still being encoded, how much of it exists so far.
    pub fn stream_length(&self) -> Option<f64> {
        *lock(&self.shared.stream_length)
    }

    /// The latest known state.
    pub fn snapshot(&self) -> PlaybackSnapshot {
        let mut snapshot = lock(&self.shared.snapshot).clone();
        // A replacement may reuse the same catalogue key. Do not hand its
        // predecessor's tracks to an immediate player_state query.
        if !lock(&self.shared.queue).is_empty() {
            snapshot.checking_resume = true;
        }
        snapshot
    }

    /// Replace whatever is playing with `location` (a path or URL).
    pub fn load(&self, location: &str, options: LoadOptions) -> PlaybackResult<()> {
        if location.trim().is_empty() {
            return Err(PlaybackError::Invalid("empty location".into()));
        }
        // A string list: entries are comma-separated, so a value with a
        // comma in it cannot be passed and is refused.
        if options
            .http_headers
            .iter()
            .any(|h| h.contains([',', '\r', '\n']))
        {
            return Err(PlaybackError::Invalid(
                "an HTTP header may not contain a comma or line break".into(),
            ));
        }
        self.ensure_alive()?;
        let start = options
            .start
            .filter(|s| *s > 0.0)
            .map_or("none".to_string(), |s| format!("{s:.3}"));
        self.set("start", start.as_str())?;
        self.set("pause", options.paused || options.resume_duration.is_some())?;
        self.set("force-media-title", options.title.as_deref().unwrap_or(""))?;
        self.set(
            "http-header-fields",
            options.http_headers.join(",").as_str(),
        )?;
        self.set(
            "rebase-start-time",
            if options.absolute_time { "no" } else { "yes" },
        )?;
        let target = options
            .stream_url
            .clone()
            .unwrap_or_else(|| location.to_string());
        lock(&self.shared.queue).push_back(Pending {
            location: location.to_string(),
            options,
        });
        if let Err(e) = self.command("loadfile", &[&target, "replace"]) {
            lock(&self.shared.queue).pop_back();
            return Err(e);
        }
        Ok(())
    }

    pub fn play(&self) -> PlaybackResult<()> {
        *lock(&self.shared.step) = None;
        self.set("pause", false)
    }

    pub fn pause(&self) -> PlaybackResult<()> {
        self.set("pause", true)
    }

    pub fn toggle_pause(&self) -> PlaybackResult<()> {
        *lock(&self.shared.step) = None;
        self.command("cycle", &["pause"])
    }

    pub fn stop(&self) -> PlaybackResult<()> {
        self.command("stop", &[])
    }

    /// A reply belongs to exactly one load, even if a different file for the
    /// same catalogue item has opened while the dialog was on screen.
    pub fn resolve_resume(&self, id: u32, seconds: Option<f64>) -> PlaybackResult<()> {
        let mut s = lock(&self.shared.snapshot);
        let review = s
            .resume_review
            .filter(|review| review.id == id)
            .filter(|_| lock(&self.shared.queue).is_empty())
            .ok_or_else(|| PlaybackError::Invalid("resume request expired".into()))?;
        let Some(seconds) = seconds else {
            // EndFile clears the pending review without starting a session.
            return self.stop();
        };
        if !seconds.is_finite() || !(0.0..review.duration).contains(&seconds) {
            return Err(PlaybackError::Invalid("outside video".into()));
        }
        self.command("seek", &[&format!("{seconds:.3}"), "absolute+exact"])?;
        if !review.keep_paused {
            self.play()?;
        }
        s.position = seconds;
        s.resume_review = None;
        Ok(())
    }

    /// Seek to an absolute position in seconds.
    pub fn seek_to(&self, seconds: f64) -> PlaybackResult<()> {
        self.command("seek", &[&format!("{:.3}", seconds.max(0.0)), "absolute"])
    }

    /// Seek relative to the current position.
    pub fn seek_by(&self, seconds: f64) -> PlaybackResult<()> {
        self.command("seek", &[&format!("{seconds:.3}"), "relative"])
    }

    /// Show the next frame and pause.
    ///
    /// When a seek is still going on, or the audio track is being changed,
    /// mpv forgets the step but not that it had started playback, and the
    /// film would play on. The event loop makes good for that.
    pub fn frame_step(&self) -> PlaybackResult<()> {
        {
            let mut step = lock(&self.shared.step);
            let frames = step.as_ref().map_or(0, |s| s.frames) + 1;
            *step = Some(Step {
                asked: Instant::now(),
                frames,
                ran: false,
                moved: 0,
            });
        }
        self.command("frame-step", &[])
    }

    pub fn frame_back_step(&self) -> PlaybackResult<()> {
        self.command("frame-back-step", &[])
    }

    pub fn set_volume(&self, volume: f64) -> PlaybackResult<()> {
        self.set("volume", volume.clamp(0.0, 150.0))
    }

    pub fn set_muted(&self, muted: bool) -> PlaybackResult<()> {
        self.set("mute", muted)
    }

    pub fn set_speed(&self, speed: f64) -> PlaybackResult<()> {
        if !(0.1..=8.0).contains(&speed) {
            return Err(PlaybackError::Invalid(
                "speed must be between 0.1 and 8".into(),
            ));
        }
        self.set("speed", speed)
    }

    /// Select an audio track by mpv id, or `None` for no audio.
    pub fn set_audio_track(&self, id: Option<i64>) -> PlaybackResult<()> {
        self.set("aid", track_value(id).as_str())
    }

    /// Select a subtitle track by mpv id, or `None` to hide subtitles.
    pub fn set_subtitle_track(&self, id: Option<i64>) -> PlaybackResult<()> {
        if id.is_none() || self.mpv.get_property::<i64>("secondary-sid").ok() == id {
            self.set("secondary-sid", "no")?;
        }
        self.set("sid", track_value(id).as_str())
    }

    pub fn set_secondary_subtitle_track(&self, id: Option<i64>) -> PlaybackResult<()> {
        if let Some(id) = id {
            let primary = self.mpv.get_property::<i64>("sid").unwrap_or(0);
            if primary <= 0 || primary == id || id <= 0 {
                return Err(PlaybackError::Invalid(
                    "Choose a different second subtitle.".into(),
                ));
            }
        }
        self.set("secondary-sid", track_value(id).as_str())
    }

    pub fn set_subtitle_style(&self, style: &crate::SubtitleStyle) -> PlaybackResult<()> {
        for (name, value) in style.options() {
            // mpv 0.37 places the second track itself and uses sub-back-color
            // without a border style. Keep applying the remaining settings.
            if matches!(name, "secondary-sub-pos" | "sub-border-style")
                && matches!(
                    self.mpv.get_property::<String>(name),
                    Err(libmpv2::Error::Raw(libmpv2::mpv_error::PropertyNotFound))
                )
            {
                continue;
            }
            self.set(name, value.as_str())?;
        }
        Ok(())
    }

    pub fn set_audio_mode(&self, mode: kinora_core::settings::AudioMode) -> PlaybackResult<()> {
        self.set("af", crate::config::audio_filter(mode))
    }

    /// Load an external subtitle file and select it.
    pub fn add_subtitle(&self, path: &str) -> PlaybackResult<()> {
        self.add_subtitle_as(path, false)
    }

    /// Resolve the ID from mpv after the synchronous sub-add. IDs are local
    /// to this file, and a sidecar might already have been auto-loaded.
    pub fn add_subtitle_as(&self, path: &str, secondary: bool) -> PlaybackResult<()> {
        let find = || {
            let tracks = self.mpv.get_property::<String>("track-list").ok()?;
            parse_tracks(&tracks)
                .into_iter()
                .find(|t| {
                    t.kind == crate::TrackKind::Subtitle
                        && t.external_filename.as_deref() == Some(path)
                })
                .map(|t| t.id)
        };
        if secondary && self.mpv.get_property::<i64>("sid").unwrap_or(0) <= 0 {
            return Err(PlaybackError::Invalid(
                "Choose the first subtitle first.".into(),
            ));
        }
        let id = match find() {
            Some(id) => id,
            None if !secondary => return self.command("sub-add", &[path, "select"]),
            None => {
                self.command("sub-add", &[path, "auto"])?;
                find().ok_or_else(|| {
                    PlaybackError::Invalid("Could not load the second subtitle.".into())
                })?
            }
        };
        if secondary {
            self.set_secondary_subtitle_track(Some(id))
        } else {
            self.set_subtitle_track(Some(id))
        }
    }

    /// Subtitle delay in seconds (positive shows subtitles later).
    pub fn set_subtitle_delay(&self, seconds: f64) -> PlaybackResult<()> {
        self.set("sub-delay", seconds)
    }

    /// Audio delay in seconds (positive plays audio later).
    pub fn set_audio_delay(&self, seconds: f64) -> PlaybackResult<()> {
        self.set("audio-delay", seconds)
    }

    pub fn set_chapter(&self, index: i64) -> PlaybackResult<()> {
        self.set("chapter", index)
    }

    /// Move `delta` chapters forward (or back when negative).
    pub fn step_chapter(&self, delta: i64) -> PlaybackResult<()> {
        self.command("add", &["chapter", &delta.to_string()])
    }

    /// Set the A point, then the B point, then clear the loop.
    pub fn cycle_ab_loop(&self) -> PlaybackResult<()> {
        self.command("ab-loop", &[])
    }

    pub fn clear_ab_loop(&self) -> PlaybackResult<()> {
        self.set("ab-loop-a", "no")?;
        self.set("ab-loop-b", "no")
    }

    /// Draw the video into `window` (an Android `Surface`, as a JNI global
    /// reference that stays valid until [`Player::detach_surface`] returns).
    pub fn attach_surface(&self, window: i64, width: i32, height: i32) -> PlaybackResult<()> {
        self.hide_video()?;
        self.set("wid", window)?;
        self.resize_surface(width, height)?;
        self.set("force-window", "yes")?;
        self.set("vo", "gpu")?;
        self.show_video()
    }

    pub fn resize_surface(&self, width: i32, height: i32) -> PlaybackResult<()> {
        self.set("android-surface-size", format!("{width}x{height}").as_str())
    }

    pub fn set_tv_audio(&self, caps: crate::tv::Capabilities) -> PlaybackResult<()> {
        self.set("audio-channels", caps.layout())
    }

    /// Only select an HDR target after the window accepted the same transfer.
    /// Returning to mpv's defaults also restores its HDR-to-SDR tone mapping.
    pub fn set_tv_target(&self, target: crate::tv::Target) -> PlaybackResult<()> {
        use crate::tv::Transfer;
        let (prim, trc) = match target.transfer {
            Transfer::Sdr => ("auto", "auto"),
            Transfer::Pq => ("bt.2020", "pq"),
            Transfer::Hlg => ("bt.2020", "hlg"),
        };
        let peak = target
            .nits
            .map_or_else(|| "auto".to_owned(), |v| v.to_string());
        self.set("target-prim", prim)?;
        self.set("target-trc", trc)?;
        self.set("target-peak", peak.as_str())
    }

    pub fn use_default_egl(&self) -> PlaybackResult<()> {
        self.set("egl-output-format", "auto")
    }

    /// Let go of the surface; the sound goes on.
    pub fn detach_surface(&self) -> PlaybackResult<()> {
        self.hide_video()?;
        self.set("vo", "null")?;
        self.set("force-window", "no")?;
        self.set("wid", 0i64)
    }

    /// Stop decoding the video while nobody sees it. The snapshot still says
    /// that it is a film.
    ///
    /// Also needed to change the video output at all: mpv starts the decoder
    /// again for each such change and empties it at once. Some of Android's
    /// decoders then never answer again, FFmpeg waits for them without an
    /// end, and with it mpv and everyone who asks it something.
    pub fn hide_video(&self) -> PlaybackResult<()> {
        self.ensure_alive()?;
        let vid: String = self
            .mpv
            .get_property("vid")
            .map_err(|e| PlaybackError::Command {
                command: "get vid".into(),
                message: describe(&e),
            })?;
        // Hidden already, or there is none.
        if vid == "no" {
            return Ok(());
        }
        let location = lock(&self.shared.snapshot).location.clone();
        *lock(&self.shared.hidden) = Some(Hidden { location, vid });
        self.set("vid", "no")
    }

    /// Undo [`Player::hide_video`].
    pub fn show_video(&self) -> PlaybackResult<()> {
        let vid = {
            let hidden = lock(&self.shared.hidden);
            let Some(h) = hidden.as_ref() else {
                return Ok(());
            };
            // Another file has tracks of its own.
            if h.location == lock(&self.shared.snapshot).location {
                h.vid.clone()
            } else {
                "auto".into()
            }
        };
        // Forgotten when mpv says that the track is back.
        self.set("vid", vid.as_str())
    }

    /// Save a PNG of the current frame to the screenshot folder; returns its path.
    pub fn screenshot(&self, with_subtitles: bool) -> PlaybackResult<PathBuf> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let path = self.screenshot_dir.join(format!("kinora-{stamp}.png"));
        let what = if with_subtitles { "subtitles" } else { "video" };
        if self.own_screenshots {
            self.ensure_alive()?;
            crate::frame::save(&self.mpv, what, &path)?;
            return Ok(path);
        }
        let path_str = path
            .to_str()
            .ok_or_else(|| PlaybackError::Invalid("screenshot path is not UTF-8".into()))?;
        self.command("screenshot-to-file", &[path_str, what])?;
        Ok(path)
    }

    /// Aspect ratio override such as `16:9`, `4:3`, `2.35:1`, or `no` for the file's own.
    pub fn set_aspect(&self, aspect: &str) -> PlaybackResult<()> {
        let valid = aspect == "no"
            || aspect
                .split_once(':')
                .is_some_and(|(a, b)| a.parse::<f64>().is_ok() && b.parse::<f64>().is_ok())
            || aspect.parse::<f64>().is_ok_and(|v| v > 0.0);
        if !valid {
            return Err(PlaybackError::Invalid(format!(
                "{aspect} is not an aspect ratio"
            )));
        }
        self.set(
            "video-aspect-override",
            if aspect == "no" { "-1" } else { aspect },
        )
    }

    pub fn set_audio_device(&self, name: &str) -> PlaybackResult<()> {
        self.set("audio-device", name)
    }

    /// Fullscreen for mpv's own window (embedded surfaces follow the app window).
    pub fn set_fullscreen(&self, fullscreen: bool) -> PlaybackResult<()> {
        self.set("fullscreen", fullscreen)
    }

    /// Keep mpv's window above other windows (a simple picture-in-picture).
    pub fn set_on_top(&self, on_top: bool) -> PlaybackResult<()> {
        self.set("ontop", on_top)
    }

    pub fn set_hwdec(&self, hwdec: HwDecode) -> PlaybackResult<()> {
        self.set("hwdec", hwdec_option(&self.surface, hwdec))
    }

    pub fn set_video_adjustments(&self, a: &VideoAdjustments) -> PlaybackResult<()> {
        if ![0, 90, 180, 270].contains(&a.rotate) {
            return Err(PlaybackError::Invalid(
                "rotation must be 0, 90, 180 or 270".into(),
            ));
        }
        for (name, value) in [
            ("brightness", a.brightness),
            ("contrast", a.contrast),
            ("saturation", a.saturation),
            ("gamma", a.gamma),
            ("hue", a.hue),
        ] {
            self.set(name, value.clamp(-100, 100))?;
        }
        self.set("deinterlace", a.deinterlace)?;
        self.set("video-rotate", a.rotate)?;
        let vf = if a.flip_horizontal {
            "lavfi=[hflip]"
        } else {
            ""
        };
        self.set("vf", vf)
    }

    fn ensure_alive(&self) -> PlaybackResult<()> {
        if self.is_alive() {
            Ok(())
        } else {
            Err(PlaybackError::ShutDown)
        }
    }

    fn command(&self, name: &str, args: &[&str]) -> PlaybackResult<()> {
        self.ensure_alive()?;
        self.mpv
            .command(name, args)
            .map_err(|e| PlaybackError::Command {
                command: std::iter::once(name)
                    .chain(args.iter().copied())
                    .collect::<Vec<_>>()
                    .join(" "),
                message: describe(&e),
            })
    }

    fn set<T: SetData + std::fmt::Debug + Clone>(
        &self,
        name: &str,
        value: T,
    ) -> PlaybackResult<()> {
        self.ensure_alive()?;
        let shown = format!("{value:?}");
        self.mpv
            .set_property(name, value)
            .map_err(|e| PlaybackError::Command {
                command: format!("set {name} {shown}"),
                message: describe(&e),
            })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn track_value(id: Option<i64>) -> String {
    id.map_or_else(|| "no".to_string(), |i| i.to_string())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

const OBSERVED: &[(&str, Format)] = &[
    ("pause", Format::Flag),
    ("idle-active", Format::Flag),
    ("paused-for-cache", Format::Flag),
    ("demuxer-cache-duration", Format::Double),
    ("time-pos", Format::Double),
    ("duration", Format::Double),
    ("volume", Format::Double),
    ("mute", Format::Flag),
    ("speed", Format::Double),
    ("track-list", Format::String),
    ("aid", Format::String),
    ("sid", Format::String),
    ("secondary-sid", Format::String),
    ("vid", Format::String),
    ("sub-delay", Format::Double),
    ("audio-delay", Format::Double),
    ("chapter-list", Format::String),
    ("chapter", Format::Int64),
    ("ab-loop-a", Format::String),
    ("ab-loop-b", Format::String),
    ("fullscreen", Format::Flag),
    ("ontop", Format::Flag),
    ("hwdec-current", Format::String),
    ("video-codec", Format::String),
    ("container-fps", Format::Double),
    ("video-params/gamma", Format::String),
    ("video-params/pixelformat", Format::String),
    ("video-params/w", Format::Int64),
    ("video-params/h", Format::Int64),
    ("video-aspect-override", Format::String),
    ("audio-device", Format::String),
    ("audio-device-list", Format::String),
    ("media-title", Format::String),
];

fn event_loop(mpv: &Mpv, shared: &Shared, sink: &dyn Fn(PlayerEvent)) {
    let mut current: Option<(String, LoadOptions)> = None;
    let mut deferred_load = false;
    let mut awaiting_frame = false;
    let mut dirty = false;
    let mut urgent = false;
    let mut last_emit = Instant::now() - STATE_INTERVAL;

    while !shared.stop.load(Ordering::Acquire) {
        let event = events::wait(mpv, 0.05);
        // Only an accepted review clears this field while the file is open.
        // Defer FileLoaded so no history row or paused checkpoint can replace
        // the original before the user chooses a position.
        if deferred_load && lock(&shared.snapshot).resume_review.is_none() {
            deferred_load = false;
            if let Some((location, _)) = &current {
                sink(PlayerEvent::FileLoaded {
                    location: location.clone(),
                });
            }
            dirty = true;
            urgent = true;
        }
        if let Some(event) = &event {
            follow_step(mpv, shared, event);
        }
        match event {
            None | Some(RawEvent::Other) => {}
            Some(RawEvent::PlaybackRestart) => {
                // Restart is also emitted after seeks and buffering. Only
                // report the first one with an actual decoded video size.
                if awaiting_frame
                    && let Some((location, _)) = &current
                    && mpv
                        .get_property::<i64>("video-params/w")
                        .is_ok_and(|w| w > 0)
                {
                    awaiting_frame = false;
                    sink(PlayerEvent::FirstFrame {
                        location: location.clone(),
                    });
                }
            }
            // Video and sound output and decoders only: the other parts of mpv
            // write addresses, which may hold a password or a token.
            Some(RawEvent::Log { part, failed, text }) => {
                if ["vo", "vd", "ao", "ad"].iter().any(|p| part.starts_with(p)) {
                    if failed {
                        tracing::warn!(part, "mpv: {text}");
                    } else {
                        tracing::debug!(part, "mpv: {text}");
                    }
                }
            }
            Some(RawEvent::Property { name, value }) => {
                if name == "duration" {
                    *lock(&shared.stream_length) = match value {
                        Value::Double(v) => Some(v),
                        _ => None,
                    };
                }
                if name == "vid" {
                    let mut hidden = lock(&shared.hidden);
                    let gone = !matches!(value, Value::Str(v) if v.parse::<i64>().is_ok());
                    if hidden.is_some() && gone {
                        continue;
                    }
                    *hidden = None;
                }
                let mut s = lock(&shared.snapshot);
                urgent |= apply_property(&mut s, name, value);
                if name == "duration"
                    && let Some(known) = current.as_ref().and_then(|(_, o)| o.duration)
                {
                    s.duration = Some(known);
                }
                dirty = true;
            }
            Some(RawEvent::StartFile) => {
                awaiting_frame = false;
                *lock(&shared.step) = None;
                current = lock(&shared.queue)
                    .pop_front()
                    .map(|p| (p.location, p.options));
                let hidden = lock(&shared.hidden).is_some();
                let mut s = lock(&shared.snapshot);
                if hidden {
                    // The film this was true for has ended.
                    s.video_track = None;
                    s.has_video = false;
                }
                s.location = current.as_ref().map(|(l, _)| l.clone());
                // A Cast handoff can arrive between StartFile and the first
                // time-pos event. Keep the requested scene during that window.
                s.position = current
                    .as_ref()
                    .and_then(|(_, o)| o.start)
                    .filter(|t| t.is_finite() && *t >= 0.)
                    .unwrap_or_default();
                s.duration = current.as_ref().and_then(|(_, o)| o.duration);
                s.checking_resume = current
                    .as_ref()
                    .is_some_and(|(_, o)| o.paused || o.resume_duration.is_some());
                s.resume_review = None;
                dirty = true;
                urgent = true;
            }
            Some(RawEvent::FileLoaded) => {
                awaiting_frame = true;
                if let Some((location, options)) = &current {
                    apply_load_options(mpv, options);
                    if let Some(previous) = options.resume_duration {
                        let review =
                            mpv.get_property::<f64>("duration")
                                .ok()
                                .and_then(|duration| {
                                    crate::ResumeReview::compare(
                                        options.start?,
                                        previous,
                                        duration,
                                        options.paused,
                                        options.edition_changed,
                                        !options.resume_chapters.is_empty()
                                            && mpv
                                                .get_property::<String>("chapter-list")
                                                .is_ok_and(|list| {
                                                    crate::resume::chapters_changed(
                                                        &options.resume_chapters,
                                                        &parse_chapters(&list),
                                                    )
                                                }),
                                    )
                                });
                        deferred_load = review.is_some();
                        {
                            let mut s = lock(&shared.snapshot);
                            s.checking_resume = false;
                            s.resume_review = review;
                        }
                        if !deferred_load && !options.paused && lock(&shared.queue).is_empty() {
                            let _ = mpv.set_property("pause", false);
                        }
                        dirty = true;
                        urgent = true;
                    }
                    if options.paused && options.resume_duration.is_none() {
                        lock(&shared.snapshot).checking_resume = false;
                        dirty = true;
                        urgent = true;
                    }
                    if !deferred_load {
                        sink(PlayerEvent::FileLoaded {
                            location: location.clone(),
                        });
                    }
                }
                // `start` applies to this file only.
                let _ = mpv.set_property("start", "none");
            }
            Some(RawEvent::EndFile { reason, error }) => {
                let reason = match EndReason::from_mpv(reason) {
                    EndReason::Eof if deferred_load => EndReason::Stopped,
                    reason => reason,
                };
                deferred_load = false;
                // mpv documents the error code for reason == ERROR only; any
                // other code (e.g. a missing sound card) is not fatal.
                let message = (error < 0).then(|| events::error_text(error));
                let message = match (reason, message) {
                    (EndReason::Error, m) => Some(m.unwrap_or_else(|| "playback failed".into())),
                    (_, Some(m)) => {
                        tracing::debug!(error = %m, "non-fatal error reported at end of file");
                        None
                    }
                    (_, None) => None,
                };
                if let Some(m) = &message {
                    tracing::warn!(error = %m, "file could not be played");
                }
                end_file(shared, sink, current.take(), reason, message);
                dirty = true;
                urgent = true;
            }
            Some(RawEvent::Shutdown) => {
                shared.alive.store(false, Ordering::Release);
                end_file(shared, sink, current.take(), EndReason::Quit, None);
                sink(PlayerEvent::Shutdown);
                tracing::info!("mpv core shut down");
                return;
            }
        }
        if dirty && (urgent || last_emit.elapsed() >= STATE_INTERVAL) {
            // Clone first: a guard in the argument would be held while the
            // sink runs, and the sink takes the service's own lock, which
            // other threads hold while asking for a snapshot.
            let snapshot = lock(&shared.snapshot).clone();
            sink(PlayerEvent::State(snapshot));
            dirty = false;
            urgent = false;
            last_emit = Instant::now();
        }
    }
}

/// Follow a frame step to its pause, and make it when mpv forgot it.
fn follow_step(mpv: &Mpv, shared: &Shared, event: &RawEvent) {
    let mut guard = lock(&shared.step);
    let Some(step) = guard.as_mut() else { return };
    if step.asked.elapsed() > STEP_EXPIRES {
        *guard = None;
        return;
    }
    let playing = || matches!(mpv.get_property::<bool>("pause"), Ok(false));
    let result = match event {
        RawEvent::Property {
            name: "pause",
            value,
        } => {
            match value {
                Value::Flag(false) => step.ran = true,
                _ if step.ran => *guard = None,
                _ => {}
            }
            return;
        }
        // A seek is done: step from where it landed. Another may follow, so
        // the step is remembered until mpv has paused.
        RawEvent::PlaybackRestart if playing() => mpv.command("frame-step", &[]),
        RawEvent::Property {
            name: "time-pos",
            value: Value::Double(_),
        } => {
            step.moved += 1;
            if step.moved <= step.frames + 1 || !playing() {
                return;
            }
            *guard = None;
            mpv.set_property("pause", true)
        }
        _ => return,
    };
    if let Err(e) = result {
        tracing::warn!(error = %describe(&e), "could not finish a frame step");
    }
}

fn end_file(
    shared: &Shared,
    sink: &dyn Fn(PlayerEvent),
    current: Option<(String, LoadOptions)>,
    reason: EndReason,
    error: Option<String>,
) {
    let Some((location, _)) = current else { return };
    let (position, duration) = {
        let mut s = lock(&shared.snapshot);
        let out = (s.position, s.duration);
        s.location = None;
        s.checking_resume = false;
        s.resume_review = None;
        s.tracks.clear();
        s.chapters.clear();
        out
    };
    sink(PlayerEvent::Ended {
        location,
        reason,
        position,
        duration,
        error,
    });
}

fn apply_load_options(mpv: &Mpv, o: &LoadOptions) {
    let set = |name: &str, value: String| {
        if let Err(e) = mpv.set_property(name, value.as_str()) {
            tracing::warn!(property = name, %value, error = %describe(&e), "could not restore playback option");
        }
    };
    // Track numbers never carry over from another cut. The UI restores an
    // optional second language only once the current tracks are available.
    set("secondary-sid", "no".into());
    for path in &o.external_subtitles {
        if let Err(e) = mpv.command("sub-add", &[path, "auto"]) {
            tracing::warn!(%path, error = %describe(&e), "could not add subtitle");
        }
    }
    if let Some(aid) = o.audio_track {
        set("aid", track_value(aid));
    }
    let sid = match (&o.subtitle_choice, o.subtitle_track) {
        (Some(choice), id) if id != Some(None) => mpv
            .get_property::<String>("track-list")
            .ok()
            // An unmatched saved language must not leave an unrelated
            // automatic (or forced-only) subtitle visible.
            .map(|list| choice.resolve(&parse_tracks(&list), id.flatten())),
        _ => o.subtitle_track,
    };
    if let Some(sid) = sid {
        set("sid", track_value(sid));
    }
    set("sub-delay", o.subtitle_delay.to_string());
    set("audio-delay", o.audio_delay.to_string());
}

/// mpv reports the aspect override as a decimal (`-1.000000` when unset);
/// show the familiar ratio names where possible.
fn aspect_label(raw: &str) -> String {
    const KNOWN: [(&str, f64); 7] = [
        ("16:9", 16.0 / 9.0),
        ("4:3", 4.0 / 3.0),
        ("21:9", 21.0 / 9.0),
        ("2.35:1", 2.35),
        ("2.39:1", 2.39),
        ("1.85:1", 1.85),
        ("1:1", 1.0),
    ];
    match raw.parse::<f64>() {
        Ok(v) if v > 0.0 => KNOWN
            .iter()
            .find(|(_, r)| (r - v).abs() < 0.005)
            .map_or_else(|| format!("{v:.3}"), |(name, _)| name.to_string()),
        Ok(_) => "no".into(),
        Err(_) if raw.contains(':') => raw.to_string(),
        Err(_) => "no".into(),
    }
}

/// Update the snapshot; returns true for changes the UI should see at once.
fn apply_property(s: &mut PlaybackSnapshot, name: &str, change: Value<'_>) -> bool {
    let flag = || matches!(change, Value::Flag(true));
    let double = || match change {
        Value::Double(v) => Some(v),
        _ => None,
    };
    let int = || match change {
        Value::Int(v) => Some(v),
        _ => None,
    };
    let text = || match change {
        Value::Str(v) => Some(v),
        _ => None,
    };
    let track_id = || text().and_then(|v| v.parse::<i64>().ok());
    let loop_point = || text().and_then(|v| v.parse::<f64>().ok());
    match name {
        "time-pos" => {
            // Keep the last position when the file unloads, for resume points.
            if let Some(v) = double() {
                s.position = v;
            }
            return false;
        }
        "demuxer-cache-duration" => {
            s.cache_seconds = double();
            return false;
        }
        "pause" => s.paused = flag(),
        "idle-active" => s.idle = flag(),
        "paused-for-cache" => s.buffering = flag(),
        "duration" => s.duration = double(),
        "volume" => s.volume = double().unwrap_or(s.volume),
        "mute" => s.muted = flag(),
        "speed" => s.speed = double().unwrap_or(s.speed),
        "track-list" => s.tracks = text().map(parse_tracks).unwrap_or_default(),
        "aid" => s.audio_track = track_id(),
        "sid" => s.subtitle_track = track_id(),
        "secondary-sid" => s.secondary_subtitle_track = track_id(),
        "vid" => {
            s.video_track = track_id();
            s.has_video = s.video_track.is_some();
        }
        "sub-delay" => s.subtitle_delay = double().unwrap_or(0.0),
        "audio-delay" => s.audio_delay = double().unwrap_or(0.0),
        "chapter-list" => s.chapters = text().map(parse_chapters).unwrap_or_default(),
        "chapter" => s.chapter = int().filter(|c| *c >= 0),
        "ab-loop-a" => s.ab_loop_a = loop_point(),
        "ab-loop-b" => s.ab_loop_b = loop_point(),
        "fullscreen" => s.fullscreen = flag(),
        "ontop" => s.on_top = flag(),
        "hwdec-current" => {
            s.hwdec = text()
                .filter(|v| !v.is_empty() && *v != "no")
                .map(String::from)
        }
        "video-codec" => s.video_codec = text().map(String::from),
        "container-fps" => s.container_fps = double(),
        "video-params/gamma" => s.transfer = text().map(String::from),
        "video-params/pixelformat" => s.pixel_format = text().map(String::from),
        "video-params/w" => s.width = int(),
        "video-params/h" => s.height = int(),
        "video-aspect-override" => s.aspect_override = aspect_label(text().unwrap_or("no")),
        "audio-device" => s.audio_device = text().unwrap_or("auto").to_string(),
        "audio-device-list" => {
            s.audio_devices = text().map(parse_audio_devices).unwrap_or_default()
        }
        "media-title" => s.media_title = text().map(String::from),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::aspect_label;

    #[test]
    fn aspect_labels() {
        assert_eq!(aspect_label("-1.000000"), "no");
        assert_eq!(aspect_label("1.777778"), "16:9");
        assert_eq!(aspect_label("1.333333"), "4:3");
        assert_eq!(aspect_label("1.600000"), "1.600");
        assert_eq!(aspect_label("no"), "no");
    }
}
