//! Keeps the library database in step with the folders on disk.
//!
//! - [`artwork`]: posters and covers stored next to the media.
//! - [`nfo`]: Kodi-style NFO files next to the media.
//! - [`scan`]: incremental scans (only new or changed files are probed).
//! - [`watch`]: filesystem watching that triggers scans when folders change.

pub mod artwork;
pub mod nfo;
pub mod remote;
pub mod scan;
pub mod watch;

pub use scan::{ScanEvent, ScanOptions, ScanReport, mirror_dir, scan_library};
pub use watch::LibraryWatcher;
