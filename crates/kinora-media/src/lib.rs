//! Media analysis for Kinora.
//!
//! - [`probe`]: technical facts (container, streams, tags) from `ffprobe`.
//! - [`identify`]: what a file is (movie, episode, track) from its path and tags.
//! - [`subtitles`]: external subtitle files that belong to a video.
//! - [`thumbnail`]: still frames extracted with `ffmpeg`.
//!
//! FFmpeg runs as separate processes rather than linked libraries: that
//! isolates crashes on broken files and keeps FFmpeg's licence at arm's
//! length (see TECHNICAL_DECISIONS.md).

pub mod caption_sync;
pub mod identify;
pub mod nfo;
pub mod probe;
mod start;
pub mod subtitles;
pub mod thumbnail;
mod tools;
pub mod webvtt;

pub use identify::{Identification, identify};
pub use probe::{MediaProbe, ProbeError, StreamInfo, StreamKind, probe};
pub use start::spawn;
pub use tools::tool_path;
