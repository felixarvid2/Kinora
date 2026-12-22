//! Libraries managed from the server itself, for a server that runs on its
//! own (a Raspberry Pi or a NAS) with no desktop app to add folders and scan.
//! Only local folders: a share is mounted by the system (`/etc/fstab`) and
//! added by its mount point.

use std::path::Path;

use kinora_core::{AppPaths, LibraryKind, remote::is_remote};
use kinora_db::{Database, Library};
use kinora_library::{ScanOptions, ScanReport, scan_library};

/// Create a library of `kind` with `folders` (absolute paths of existing
/// folders, stored in canonical form). Nothing is created if a folder is
/// wrong.
pub async fn add_library(
    db: &Database,
    name: &str,
    kind: &str,
    folders: &[String],
) -> anyhow::Result<Library> {
    let kind = LibraryKind::parse(kind).ok_or_else(|| {
        let all: Vec<&str> = LibraryKind::ALL.iter().map(|k| k.as_str()).collect();
        anyhow::anyhow!("the kind must be one of {}", all.join(", "))
    })?;
    if folders.is_empty() {
        anyhow::bail!("give at least one folder");
    }
    let mut canonical = Vec::new();
    for f in folders {
        if is_remote(f) {
            anyhow::bail!(
                "{f}: the server adds local folders only; mount the share (for example in /etc/fstab) and add its mount point"
            );
        }
        let p = Path::new(f);
        if !p.is_absolute() || !p.is_dir() {
            anyhow::bail!("{f} is not a folder (give its full path)");
        }
        canonical.push(
            kinora_core::paths::canonical(p)?
                .to_string_lossy()
                .into_owned(),
        );
    }
    let library = db.create_library(name, kind).await?;
    for f in &canonical {
        if let Err(e) = db.add_library_folder(library.id, f).await {
            db.delete_library(library.id).await?;
            return Err(e.into());
        }
    }
    Ok(db.get_library(library.id).await?)
}

/// The library called `name` (case does not matter).
pub async fn find_library(db: &Database, name: &str) -> anyhow::Result<Library> {
    db.list_libraries()
        .await?
        .into_iter()
        .find(|l| l.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| anyhow::anyhow!("no library named {name:?}"))
}

/// Whether the server can scan this library: only when every folder is
/// local. Folders on shares are read through the desktop app's saved
/// credentials; scanning them here would find them unreachable and mark
/// their files missing.
pub fn scannable(library: &Library) -> bool {
    library.folders.iter().all(|f| !is_remote(&f.path))
}

/// Scan `libraries` one after the other, skipping those with folders on
/// shares. Returns a report per scanned library, and the names skipped.
pub async fn scan(
    db: &Database,
    paths: &AppPaths,
    libraries: &[Library],
    thumbnails: bool,
) -> anyhow::Result<(Vec<(String, ScanReport)>, Vec<String>)> {
    let options = ScanOptions {
        generate_thumbnails: thumbnails,
        ..Default::default()
    };
    let mut done = Vec::new();
    let mut skipped = Vec::new();
    for library in libraries {
        if !scannable(library) {
            skipped.push(library.name.clone());
            continue;
        }
        let report = scan_library(db, paths, library.id, &options, &|_| {}).await?;
        done.push((library.name.clone(), report));
    }
    Ok((done, skipped))
}

/// Where the server reads a TMDB key from (TMDB is the film source; shows
/// and music need no key). Never a command-line argument, which every user
/// of the machine can read in the process list.
pub const TMDB_KEY_ENV: &str = "KINORA_TMDB_API_KEY";

/// Look up online metadata (titles, descriptions, posters) for the items of
/// `libraries` that have none yet, as the desktop app does after a scan:
/// TVmaze for shows, MusicBrainz for music, TMDB for films when a key is
/// set. Providers are asked at their published rates. Libraries on shares
/// are left to the desktop app, like their scans. With `retry`, items that
/// found no match before are tried again.
pub async fn match_metadata(
    db: &Database,
    paths: &AppPaths,
    libraries: &[Library],
    language: &str,
    retry: bool,
) -> anyhow::Result<Vec<(String, kinora_metadata::MatchReport)>> {
    let config = kinora_metadata::ProviderConfig {
        tmdb_api_key: std::env::var(TMDB_KEY_ENV)
            .ok()
            .filter(|k| !k.trim().is_empty()),
        language: language.to_string(),
        enabled: Vec::new(),
    };
    let matcher = kinora_metadata::Matcher::new(db.clone(), paths.clone(), config)?;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut out = Vec::new();
    for library in libraries.iter().filter(|l| scannable(l)) {
        let report = matcher
            .match_library(library.id, retry, &cancel, &|_, _, _| {})
            .await?;
        out.push((library.name.clone(), report));
    }
    Ok(out)
}
