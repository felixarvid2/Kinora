//! Locations of everything Kinora writes to disk.
//!
//! All data lives in one directory tree that the user owns. Setting the
//! `KINORA_DATA_DIR` environment variable relocates the whole tree, which is
//! used for portable installs and for tests.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "KINORA_DATA_DIR";

/// The absolute path of an existing file or folder, links resolved, in the one
/// form that Kinora stores and compares.
///
/// On Windows `canonicalize` answers `\\?\C:\Films`, which is the same file as
/// `C:\Films` but another text; without the prefix a file has one spelling
/// wherever it is opened from.
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let full = path.canonicalize()?;
    Ok(match full.to_str().and_then(without_verbatim_prefix) {
        Some(plain) => plain.into(),
        None => full,
    })
}

/// `\\?\C:\Films` → `C:\Films`, `\\?\UNC\nas\films` → `\\nas\films`; `None`
/// for a path without the prefix, or with one that has no plain form.
fn without_verbatim_prefix(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    let drive = rest.as_bytes();
    (drive.len() > 2 && drive[0].is_ascii_alphabetic() && drive[1] == b':' && drive[2] == b'\\')
        .then(|| rest.to_string())
}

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
    fn verbatim_windows_paths_get_their_plain_form() {
        for (path, plain) in [
            (r"\\?\C:\Films\Åsa.mkv", Some(r"C:\Films\Åsa.mkv")),
            (r"\\?\D:\", Some(r"D:\")),
            (r"\\?\UNC\nas\films\a.mkv", Some(r"\\nas\films\a.mkv")),
            (r"\\?\Volume{4c1b02c1}\a.mkv", None),
            (r"C:\Films", None),
            ("/home/me/Films", None),
        ] {
            assert_eq!(without_verbatim_prefix(path).as_deref(), plain, "{path}");
        }
    }

    #[test]
    fn a_canonical_path_has_no_prefix_and_names_the_same_file() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.mkv"), b"x").unwrap();
        let path = canonical(&tmp.path().join(".").join("a.mkv")).unwrap();
        assert!(!path.to_str().unwrap().starts_with(r"\\?\"), "{path:?}");
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
        // A file found below a canonical folder is spelled the same way.
        assert_eq!(canonical(tmp.path()).unwrap().join("a.mkv"), path);
        assert!(canonical(&tmp.path().join("missing")).is_err());
    }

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
