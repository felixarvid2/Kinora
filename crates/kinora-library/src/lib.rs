//! Keeps the library database in step with the folders on disk.
//!
//! - [`artwork`]: posters and covers stored next to the media.
//! - [`scan`]: incremental scans (only new or changed files are probed).
//! - [`watch`]: filesystem watching that triggers scans when folders change.

pub mod artwork;
pub mod scan;
pub mod watch;

pub use scan::{ScanEvent, ScanOptions, ScanReport, scan_library};
pub use watch::LibraryWatcher;
