//! Locations of everything Kinora writes to disk.
//!
//! All data lives in one directory tree that the user owns. Setting the
//! `KINORA_DATA_DIR` environment variable relocates the whole tree, which is
//! used for portable installs and for tests.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "KINORA_DATA_DIR";

/// Resolved application directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    /// Resolve paths from the environment or the platform's standard location
    /// (`~/.local/share/kinora` on Linux, `%APPDATA%\Kinora\data` on Windows,
    /// `~/Library/Application Support/app.kinora.Kinora` on macOS).
    pub fn discover() -> Result<Self> {
        if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::at(PathBuf::from(dir)));
        }
        let dirs = directories::ProjectDirs::from("app", "Kinora", "Kinora")
            .ok_or(Error::NoHomeDirectory)?;
        Ok(Self::at(dirs.data_dir().to_path_buf()))
    }

    /// Use an explicit root directory.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The SQLite library database.
    pub fn database(&self) -> PathBuf {
        self.root.join("library.db")
    }

    /// Downloaded posters, backdrops and other artwork.
    pub fn artwork_cache(&self) -> PathBuf {
        self.root.join("cache").join("artwork")
    }

    /// Subtitles downloaded by subtitle plugins.
    pub fn subtitle_cache(&self) -> PathBuf {
        self.root.join("cache").join("subtitles")
    }

    /// Thumbnails generated locally from video files.
    pub fn thumbnail_cache(&self) -> PathBuf {
        self.root.join("cache").join("thumbnails")
    }

    /// Local copies of the small files beside media on network shares
    /// (NFO files, artwork, subtitles), one folder per library folder.
    pub fn network_mirror(&self) -> PathBuf {
        self.root.join("cache").join("network")
    }

    /// Posters and backdrops of Kinora servers the app is signed in to,
    /// one folder per server.
    pub fn remote_cache(&self) -> PathBuf {
        self.root.join("cache").join("remote")
    }

    /// Offline copies of items on Kinora servers, one folder per server.
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// Rolling log files.
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// Screenshots taken during playback.
    pub fn screenshots(&self) -> PathBuf {
        self.root.join("screenshots")
    }

    /// Database backups.
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    /// Installed plugins.
    pub fn plugins(&self) -> PathBuf {
        self.root.join("plugins")
    }

    /// Create every directory in the tree.
    pub fn ensure(&self) -> Result<()> {
        for dir in [
            self.root.clone(),
            self.artwork_cache(),
            self.thumbnail_cache(),
            self.logs(),
            self.screenshots(),
            self.backups(),
            self.plugins(),
        ] {
            std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_creates_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(tmp.path().join("data"));
        paths.ensure().unwrap();
        assert!(paths.artwork_cache().is_dir());
        assert!(paths.logs().is_dir());
        assert_eq!(paths.database(), tmp.path().join("data/library.db"));
    }
}
