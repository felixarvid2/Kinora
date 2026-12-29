//! Shared building blocks for every Kinora subsystem.
//!
//! This crate deliberately has no async runtime, database or UI dependency so
//! that it can be used by the desktop app, the headless server and tests alike.

pub mod country;
pub mod error;
pub mod language;
pub mod logging;
pub mod m3u;
pub mod media_kind;
pub mod paths;
pub mod remote;
pub mod settings;

pub use error::{Error, Result};
pub use media_kind::{LibraryKind, MediaKind};
pub use paths::AppPaths;
pub use settings::AppSettings;

/// Human readable application name.
pub const APP_NAME: &str = "Kinora";
/// Application version, taken from the workspace manifest.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
