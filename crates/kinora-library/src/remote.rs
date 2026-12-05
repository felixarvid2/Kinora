//! Library folders on network shares. The scanner walks them through
//! [`RemoteFs`]. Media files stay on the share and are probed through a
//! URL; the small files beside them (NFO files, artwork, subtitles) are
//! copied into a local mirror, so the NFO, artwork and subtitle code reads
//! them like local files and the player loads subtitles without the network.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use kinora_core::remote::{RemoteFs, join_uri};
use kinora_core::{LibraryKind, MediaKind};
use kinora_db::ArtworkSource;

use crate::scan::{Found, SubtitlesByDir, ignored_name, is_sample};

/// Largest NFO file copied.
const NFO_LIMIT: u64 = 4 << 20;
/// Largest image or subtitle file copied.
const SIDECAR_LIMIT: u64 = 40 << 20;
const IMAGE_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "tbn"];

/// Pairs of (remote folder URI, local mirror folder).
pub type Mirrors = Vec<(String, PathBuf)>;

/// The limit for a small file worth mirroring, or `None` for other files.
fn sidecar_limit(name: &str) -> Option<u64> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    if ext == "nfo" {
        Some(NFO_LIMIT)
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str())
        || MediaKind::from_path(Path::new(name)) == Some(MediaKind::Subtitle)
    {
        Some(SIDECAR_LIMIT)
    } else {
        None
    }
}

fn mtime_of(path: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some((meta.len(), mtime))
}

/// Walk `root` (a URI) and mirror its small files into `mirror`. Returns
/// the media files a library of `kind` indexes and the subtitle files
/// (mirror paths) by the media's folder URI. Fails when the share cannot
/// be read, so an offline share marks files missing instead of deleting.
pub(crate) async fn walk(
    fs: &dyn RemoteFs,
    root: &str,
    kind: LibraryKind,
    mirror: &Path,
) -> std::io::Result<(Vec<Found>, SubtitlesByDir)> {
    let root = root.trim_end_matches('/');
    let mut media = Vec::new();
    let mut subs: SubtitlesByDir = HashMap::new();
    let mut kept: HashSet<PathBuf> = HashSet::new();
    let mut pending = vec![String::new()];
    while let Some(rel_dir) = pending.pop() {
        let dir_uri = if rel_dir.is_empty() {
            root.to_string()
        } else {
            join_uri(root, &rel_dir)
        };
        let entries = match fs.list(&dir_uri).await {
            Ok(e) => e,
            // A folder this account may not open is skipped, like locally.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && !rel_dir.is_empty() => {
                tracing::debug!(folder = %dir_uri, error = %e, "skipping a folder without access");
                continue;
            }
            Err(e) => return Err(e),
        };
        for e in entries {
            if ignored_name(&e.name, e.is_dir) {
                continue;
            }
            let rel = if rel_dir.is_empty() {
                e.name.clone()
            } else {
                format!("{rel_dir}/{}", e.name)
            };
            if e.is_dir {
                pending.push(rel);
                continue;
            }
            let uri = join_uri(root, &rel);
            let path = PathBuf::from(&uri);
            let mtime = e.modified.unwrap_or(0);
            match MediaKind::from_path(&path) {
                Some(k) if k != MediaKind::Subtitle && kind.accepts(k) && !is_sample(&path) => {
                    media.push(Found {
                        path,
                        size: e.size as i64,
                        mtime,
                    });
                    continue;
                }
                _ => {}
            }
            let Some(limit) = sidecar_limit(&e.name) else {
                continue;
            };
            if e.size > limit {
                continue;
            }
            let local = mirror.join(&rel);
            let fresh = mtime_of(&local) == Some((e.size, mtime));
            if !fresh {
                match fs.read(&uri, limit).await {
                    Ok(bytes) => {
                        if let Err(err) = store(&local, &bytes, mtime) {
                            tracing::warn!(path = %local.display(), error = %err, "cannot mirror a file from a share");
                            continue;
                        }
                    }
                    Err(err) => {
                        tracing::debug!(%uri, error = %err, "cannot read a file on a share");
                        continue;
                    }
                }
            }
            if MediaKind::from_path(&path) == Some(MediaKind::Subtitle) {
                let dir = PathBuf::from(if rel_dir.is_empty() {
                    root.to_string()
                } else {
                    join_uri(root, &rel_dir)
                });
                subs.entry(dir).or_default().push(local.clone());
            }
            kept.insert(local);
        }
    }
    prune(mirror, &kept);
    Ok((media, subs))
}

fn store(local: &Path, bytes: &[u8], mtime: i64) -> std::io::Result<()> {
    if let Some(dir) = local.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = local.with_extension("kinora-part");
    std::fs::write(&tmp, bytes)?;
    let file = std::fs::File::options().write(true).open(&tmp)?;
    file.set_modified(UNIX_EPOCH + Duration::from_secs(mtime.max(0) as u64))?;
    drop(file);
    std::fs::rename(&tmp, local)
}

/// Delete mirrored files that are no longer on the share.
fn prune(mirror: &Path, kept: &HashSet<PathBuf>) {
    let Ok(walk) = std::fs::read_dir(mirror) else {
        return;
    };
    drop(walk);
    for entry in walkdir::WalkDir::new(mirror)
        .contents_first(true)
        .into_iter()
        .filter_map(Result::ok)
    {
        let p = entry.path();
        if entry.file_type().is_file() && !kept.contains(p) {
            let _ = std::fs::remove_file(p);
        } else if entry.file_type().is_dir() && p != mirror {
            // Only empty folders go; remove_dir fails on the others.
            let _ = std::fs::remove_dir(p);
        }
    }
}

/// Point sources on network shares at their mirrored copies.
pub(crate) fn localise(sources: &mut [ArtworkSource], mirrors: &[(String, PathBuf)]) {
    for s in sources {
        for (uri, local) in mirrors {
            let prefix = format!("{}/", uri.trim_end_matches('/'));
            if let Some(rest) = s.path.strip_prefix(&prefix) {
                s.path = local.join(rest).to_string_lossy().into_owned();
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_files_worth_mirroring() {
        assert_eq!(sidecar_limit("movie.NFO"), Some(NFO_LIMIT));
        assert_eq!(sidecar_limit("poster.jpg"), Some(SIDECAR_LIMIT));
        assert_eq!(sidecar_limit("Film.en.srt"), Some(SIDECAR_LIMIT));
        assert_eq!(sidecar_limit("Film.mkv"), None);
        assert_eq!(sidecar_limit("README"), None);
    }

    #[test]
    fn sources_point_at_the_mirror() {
        let mut s = vec![ArtworkSource {
            item_id: 1,
            kind: "movie".into(),
            path: "smb://nas/media/Movies/Heat (1995)/Heat.mkv".into(),
            parent: None,
            parent_season: None,
            grandparent: None,
        }];
        localise(
            &mut s,
            &[("smb://nas/media/Movies".into(), PathBuf::from("/m/7"))],
        );
        assert_eq!(
            PathBuf::from(&s[0].path),
            PathBuf::from("/m/7").join("Heat (1995)/Heat.mkv")
        );
    }
}
