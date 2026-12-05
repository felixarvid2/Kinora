//! Keeps the library database in step with the folders on disk.
//!
//! - [`scan`]: incremental scans (only new or changed files are probed).
//! - [`watch`]: filesystem watching that triggers scans when folders change.

pub mod scan;
pub mod watch;

pub use scan::{ScanEvent, ScanOptions, ScanReport, scan_library};
pub use watch::LibraryWatcher;
