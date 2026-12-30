//! Kinora's playback engine: a thin, typed layer over libmpv.
//!
//! The engine knows nothing about the media library. It plays a *location*
//! (a local path or URL), reports its state through [`PlayerEvent`]s and is
//! controlled through [`Player`] methods. The desktop app decides what to do
//! with those events (saving resume points, history, ...).
//!
//! Where the video appears is a [`VideoSurface`] decision made when the
//! player is created; see `ARCHITECTURE.md` for the per-platform strategy.

mod config;
mod error;
mod events;
mod frame;
mod player;
mod queue;
#[cfg(target_os = "linux")]
mod render;
mod resume;
#[cfg(target_os = "linux")]
pub use render::Renderer;
mod state;
mod subtitles;
pub mod tv;
pub use subtitles::SubtitleChoice;

pub use config::{PlayerConfig, SubtitleStyle, VideoSurface};
pub use error::{PlaybackError, PlaybackResult};
pub use player::{LoadOptions, Player, VideoAdjustments};
pub use queue::{Queue, QueueEntry, RepeatMode};
pub use resume::ResumeReview;
pub use state::{AudioDevice, Chapter, EndReason, PlaybackSnapshot, PlayerEvent, Track, TrackKind};

/// The libmpv client API version this process loaded, as `(major, minor)`.
pub fn mpv_api_version() -> (u32, u32) {
    // SAFETY: a plain getter with no preconditions.
    let v = unsafe { libmpv2_sys::mpv_client_api_version() } as u32;
    (v >> 16, v & 0xffff)
}
