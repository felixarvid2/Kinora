//! Incremental library scans.
//!
//! A scan walks each folder, compares what it finds with the database by
//! path, size and modification time, probes only new or changed files, places
//! them in the item hierarchy and flags files that disappeared. Files that
//! disappear keep their items and watch state (`missing_since`), so an
//! unplugged drive does not erase anything.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, UNIX_EPOCH};

use kinora_core::remote::{RemoteFs, is_remote};
use kinora_core::{AppPaths, LibraryKind, MediaKind};
use kinora_db::{
    Database, DbError, FileRecord, ItemPlacement, LibraryFolder, StreamRecord, SubtitleRecord,
};
use kinora_media::{Identification, MediaProbe, identify, probe, subtitles, thumbnail};
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// How many ffprobe processes run at once.
const PROBE_CONCURRENCY: usize = 4;

/// How many folders below a library folder a scan looks in. A link chain that
/// does not loop is still stopped here, so a hostile tree cannot run forever.
const MAX_DEPTH: usize = 64;

/// How many skipped links and folders a scan report lists. The rest are left
/// out, so a folder full of links costs no memory.
const MAX_SKIPPED: usize = 100;

#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    /// Extract a frame for videos without artwork.
    pub generate_thumbnails: bool,
    /// Set to stop the scan early (it stops between files).
    pub cancel: Arc<AtomicBool>,
    /// Access to network shares, for folders given as URIs (`smb://…`).
    /// Without it such folders count as unreachable.
    pub remote: Option<Arc<dyn RemoteFs>>,
}

/// A link or folder a scan left out, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedPath {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub library_id: i64,
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub missing: usize,
    pub restored: usize,
    pub thumbnails: usize,
    /// Images found next to the media and stored.
    pub local_artwork: usize,
    /// NFO files applied (new or changed).
    pub nfo_files: usize,
    pub removed_items: u64,
    /// Files that could not be read, with the reason.
    pub errors: Vec<(String, String)>,
    /// Links and folders the walk left out, with the reason.
    pub skipped: Vec<SkippedPath>,
    pub cancelled: bool,
    pub duration_ms: u128,
}

/// Progress reported while scanning.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ScanEvent {
    Started {
        library_id: i64,
    },
    Progress {
        library_id: i64,
        done: usize,
        total: usize,
        current: String,
    },
    Finished {
        report: ScanReport,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error(transparent)]
    Db(#[from] DbError),
}

pub(crate) struct Found {
    pub(crate) path: PathBuf,
    pub(crate) size: i64,
    pub(crate) mtime: i64,
}

/// Scan every folder of a library.
pub async fn scan_library(
    db: &Database,
    paths: &AppPaths,
    library_id: i64,
    options: &ScanOptions,
    progress: &(dyn Fn(ScanEvent) + Send + Sync),
) -> Result<ScanReport, ScanError> {
    let started = Instant::now();
    let library = db.get_library(library_id).await?;
    let mut report = ScanReport {
        library_id,
        ..Default::default()
    };
    progress(ScanEvent::Started { library_id });
    tracing::info!(library = %library.name, folders = library.folders.len(), "scan started");

    for folder in &library.folders {
        if options.cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        scan_folder(
            db,
            paths,
            library.kind,
            folder,
            options,
            &mut report,
            progress,
        )
        .await?;
    }

    if !report.cancelled {
        // Folders on shares are read from their local mirrors.
        let mirrors: crate::remote::Mirrors = library
            .folders
            .iter()
            .filter(|f| is_remote(&f.path))
            .map(|f| (f.path.clone(), mirror_dir(paths, f.id)))
            .collect();
        let roots: Vec<PathBuf> = library
            .folders
            .iter()
            .map(|f| {
                if is_remote(&f.path) {
                    mirror_dir(paths, f.id)
                } else {
                    PathBuf::from(&f.path)
                }
            })
            .collect();
        report.nfo_files = crate::nfo::apply_nfos(db, library_id, roots.clone(), &mirrors).await?;
        report.local_artwork =
            crate::artwork::apply_local_artwork(db, paths, library_id, roots, &mirrors).await?;
    }
    if options.generate_thumbnails && !report.cancelled && library.kind != LibraryKind::Music {
        report.thumbnails = generate_thumbnails(db, paths, library_id, options).await?;
    }
    report.removed_items = db.prune_empty_items(library_id).await?;
    report.duration_ms = started.elapsed().as_millis();
    tracing::info!(
        library = %library.name, added = report.added, updated = report.updated, unchanged = report.unchanged,
        missing = report.missing, errors = report.errors.len(), ms = report.duration_ms, "scan finished"
    );
    progress(ScanEvent::Finished {
        report: report.clone(),
    });
    Ok(report)
}

/// Where the small files of a library folder on a share are mirrored.
pub fn mirror_dir(paths: &AppPaths, folder_id: i64) -> PathBuf {
    paths.network_mirror().join(folder_id.to_string())
}

#[allow(clippy::too_many_arguments)]
async fn scan_folder(
    db: &Database,
    paths: &AppPaths,
    kind: LibraryKind,
    folder: &LibraryFolder,
    options: &ScanOptions,
    report: &mut ScanReport,
    progress: &(dyn Fn(ScanEvent) + Send + Sync),
) -> Result<(), ScanError> {
    let root = PathBuf::from(&folder.path);
    let known: HashMap<String, kinora_db::KnownFile> = db
        .files_in_folder(folder.id)
        .await?
        .into_iter()
        .map(|f| (f.path.clone(), f))
        .collect();

    let remote = is_remote(&folder.path);
    let walked = if remote {
        match &options.remote {
            Some(fs) => crate::remote::walk(
                fs.as_ref(),
                &folder.path,
                kind,
                &mirror_dir(paths, folder.id),
            )
            .await
            .map(|(media, subtitles)| Walked {
                media,
                subtitles,
                skipped: Vec::new(),
                unreadable: Vec::new(),
            }),
            None => Err(std::io::Error::other("network folders cannot be read here")),
        }
    } else {
        let walk_root = root.clone();
        tokio::task::spawn_blocking(move || walk(&walk_root, kind))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
    };
    let walked = match walked {
        Ok(v) => v,
        Err(e) => {
            // The folder is unreachable (unplugged drive, offline share):
            // keep everything, flag the files as missing.
            tracing::warn!(folder = %folder.path, error = %e, "library folder is not reachable");
            report.errors.push((folder.path.clone(), e.to_string()));
            let ids: Vec<i64> = known
                .values()
                .filter(|f| f.missing_since.is_none())
                .map(|f| f.id)
                .collect();
            report.missing += ids.len();
            db.mark_files_missing(&ids).await?;
            return Ok(());
        }
    };
    // The report covers the first MAX_SKIPPED paths of the whole scan.
    let room = MAX_SKIPPED.saturating_sub(report.skipped.len());
    report.skipped.extend(walked.skipped.into_iter().take(room));
    for (path, error) in &walked.unreadable {
        tracing::warn!(path = %path, error = %error, "cannot be read");
    }
    report.errors.extend(walked.unreadable);
    let Walked {
        media,
        subtitles: subtitle_files,
        ..
    } = walked;

    let seen: HashSet<String> = media.iter().map(|f| f.path.display().to_string()).collect();
    let mut to_probe = Vec::new();
    for f in media {
        let key = f.path.display().to_string();
        match known.get(&key) {
            Some(k) if k.size_bytes == f.size && k.modified_at == f.mtime => {
                if k.missing_since.is_some() {
                    db.touch_file(k.id, f.size, f.mtime).await?;
                    report.restored += 1;
                }
                if k.linked {
                    report.unchanged += 1;
                } else {
                    to_probe.push((f, false));
                }
            }
            Some(_) => to_probe.push((f, true)),
            None => to_probe.push((f, false)),
        }
    }

    let total = to_probe.len();
    let semaphore = Arc::new(Semaphore::new(PROBE_CONCURRENCY));
    let mut tasks = JoinSet::new();
    for (f, changed) in to_probe {
        let permit = Arc::clone(&semaphore);
        let fs = options.remote.clone().filter(|_| remote);
        tasks.spawn(async move {
            let _permit = permit.acquire_owned().await;
            let result = match fs {
                // Files on shares are probed through the stream proxy.
                Some(fs) => match fs.stream_url(&f.path.display().to_string()).await {
                    Ok(url) => probe(Path::new(&url)).await,
                    Err(e) => Err(kinora_media::ProbeError::Failed(e.to_string())),
                },
                None => probe(&f.path).await,
            };
            (f, changed, result)
        });
    }
    let mut done = 0;
    while let Some(joined) = tasks.join_next().await {
        let Ok((f, changed, probed)) = joined else {
            continue;
        };
        done += 1;
        if options.cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            tasks.abort_all();
            break;
        }
        let path_str = f.path.display().to_string();
        progress(ScanEvent::Progress {
            library_id: folder.library_id,
            done,
            total,
            current: path_str.clone(),
        });
        let probe = match probed {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::debug!(path = %path_str, error = %e, "probe failed");
                report.errors.push((path_str.clone(), e.to_string()));
                None
            }
        };
        let relative = f.path.strip_prefix(&root).unwrap_or(&f.path).to_path_buf();
        let subs = subtitle_files
            .get(f.path.parent().unwrap_or(Path::new("")))
            .map(|s| subtitles::find_for(&f.path, s));
        let record = file_record(folder, &f, probe.as_ref(), subs.unwrap_or_default());
        let file_id = db.upsert_file(&record).await?;
        let linked = known.get(&path_str).is_some_and(|k| k.linked);
        if !linked {
            let placement = placement(identify(kind, &relative, probe.as_ref()));
            db.place_file(folder.library_id, file_id, &placement)
                .await?;
        }
        if known.contains_key(&path_str) && changed {
            report.updated += 1;
        } else if known.contains_key(&path_str) {
            report.unchanged += 1;
        } else {
            report.added += 1;
        }
    }

    if !report.cancelled {
        let gone: Vec<i64> = known
            .values()
            .filter(|k| k.missing_since.is_none() && !seen.contains(&k.path))
            .map(|k| k.id)
            .collect();
        report.missing += gone.len();
        db.mark_files_missing(&gone).await?;
        db.mark_folder_scanned(folder.id).await?;
    }
    Ok(())
}

/// Subtitle files grouped by the directory they are in.
pub(crate) type SubtitlesByDir = HashMap<PathBuf, Vec<PathBuf>>;

/// Everything a local folder walk found.
pub(crate) struct Walked {
    pub(crate) media: Vec<Found>,
    pub(crate) subtitles: SubtitlesByDir,
    pub(crate) skipped: Vec<SkippedPath>,
    /// What the system did not let the scan read, and what it said.
    pub(crate) unreadable: Vec<(String, String)>,
}

/// Walk a folder; returns the media files a library of `kind` indexes, the
/// subtitle files found next to them and the links it did not follow.
///
/// Links are resolved here rather than by `walkdir`, so each one can be kept
/// inside the library, followed once and reported when it is not:
///
/// - a link whose target is outside the library is skipped and never read;
/// - a link to a folder on the path that led to it is a loop, and a link to
///   anything already found adds no second row;
/// - a link that cannot be resolved is dangling;
/// - no folder below MAX_DEPTH is entered.
///
/// A stored path keeps the form of the library folder as it was added (a
/// library folder can itself be a link), so existing rows do not move.
fn walk(root: &Path, kind: LibraryKind) -> std::io::Result<Walked> {
    std::fs::read_dir(root)?; // fail early when the folder is unreachable
    let canonical_root = std::fs::canonicalize(root)?;
    let mut walker = Walker {
        root,
        canonical_root: &canonical_root,
        kind,
        out: Walked {
            media: Vec::new(),
            subtitles: HashMap::new(),
            skipped: Vec::new(),
            unreadable: Vec::new(),
        },
        seen: HashSet::from([root.to_path_buf()]),
        ancestors: vec![root.to_path_buf()],
    };
    walker.descend(root, 0);
    Ok(walker.out)
}

struct Walker<'a> {
    root: &'a Path,
    canonical_root: &'a Path,
    kind: LibraryKind,
    out: Walked,
    /// Paths in the library folder's own form that were already found.
    seen: HashSet<PathBuf>,
    /// The folders above the one being walked, for loop detection.
    ancestors: Vec<PathBuf>,
}

impl Walker<'_> {
    fn descend(&mut self, dir: &Path, depth: usize) {
        let read = match std::fs::read_dir(dir) {
            Ok(read) => read,
            Err(e) => return self.unreadable(dir, &e),
        };
        let mut entries = Vec::new();
        for entry in read {
            match entry {
                Ok(entry) => entries.push(entry),
                Err(e) => self.unreadable(dir, &e),
            }
        }
        // A stable order keeps the report's first MAX_SKIPPED paths the same.
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(e) => {
                    self.unreadable(&path, &e);
                    continue;
                }
            };
            if file_type.is_symlink() {
                self.follow_link(&path, &name, depth);
            } else if file_type.is_dir() {
                if ignored_name(&name, true) {
                    continue;
                }
                if depth >= MAX_DEPTH {
                    self.skip(&path, "too deep");
                } else if self.seen.insert(path.clone()) {
                    self.ancestors.push(path.clone());
                    self.descend(&path, depth + 1);
                    self.ancestors.pop();
                }
            } else if file_type.is_file() {
                let meta = match entry.metadata() {
                    Ok(meta) => meta,
                    Err(e) => {
                        self.unreadable(&path, &e);
                        continue;
                    }
                };
                if self.seen.insert(path.clone()) {
                    self.add(&path, &meta);
                }
            }
        }
    }

    fn follow_link(&mut self, path: &Path, name: &str, depth: usize) {
        let target = match std::fs::canonicalize(path) {
            Ok(target) => target,
            Err(_) => return self.skip(path, "dangling"),
        };
        let Ok(relative) = target.strip_prefix(self.canonical_root) else {
            return self.skip(path, "outside the library");
        };
        let Ok(meta) = std::fs::metadata(&target) else {
            return self.skip(path, "dangling");
        };
        // Map the target back into the library folder's own form, so a link
        // and the file or folder reached directly share one path.
        let mapped = self.root.join(relative);
        if meta.is_dir() {
            if ignored_name(name, true) {
                return;
            }
            if self.ancestors.contains(&mapped) {
                return self.skip(path, "loop");
            }
            if depth >= MAX_DEPTH {
                return self.skip(path, "too deep");
            }
            if !self.seen.insert(mapped.clone()) {
                return self.skip(path, "already found");
            }
            self.ancestors.push(mapped.clone());
            self.descend(&mapped, depth + 1);
            self.ancestors.pop();
        } else if meta.is_file() {
            if !self.seen.insert(mapped.clone()) {
                return self.skip(path, "already found");
            }
            self.add(&mapped, &meta);
        }
    }

    fn add(&mut self, path: &Path, meta: &std::fs::Metadata) {
        match MediaKind::from_path(path) {
            Some(MediaKind::Subtitle) => {
                self.out
                    .subtitles
                    .entry(path.parent().unwrap_or(self.root).to_path_buf())
                    .or_default()
                    .push(path.to_path_buf());
            }
            Some(k) if self.kind.accepts(k) && !is_sample(path) => {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                self.out.media.push(Found {
                    path: path.to_path_buf(),
                    size: meta.len() as i64,
                    mtime,
                });
            }
            _ => {}
        }
    }

    fn unreadable(&mut self, path: &Path, error: &std::io::Error) {
        self.out
            .unreadable
            .push((path.display().to_string(), error.to_string()));
    }

    fn skip(&mut self, path: &Path, reason: &str) {
        if self.out.skipped.len() < MAX_SKIPPED {
            self.out.skipped.push(SkippedPath {
                path: path.display().to_string(),
                reason: reason.to_string(),
            });
        }
    }
}

pub(crate) fn ignored_name(name: &str, is_dir: bool) -> bool {
    name.starts_with('.')
        || (is_dir
            && matches!(
                name,
                "@eaDir" | "$RECYCLE.BIN" | "System Volume Information" | "#recycle" | "lost+found"
            ))
}

/// Release "sample" clips (`movie-sample.mkv`, `Sample/…`).
pub(crate) fn is_sample(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let in_sample_dir = path
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n.eq_ignore_ascii_case("sample"));
    in_sample_dir
        || stem == "sample"
        || stem.ends_with("-sample")
        || stem.ends_with(".sample")
        || stem.ends_with("_sample")
}

fn file_record(
    folder: &LibraryFolder,
    f: &Found,
    probe: Option<&MediaProbe>,
    subs: Vec<subtitles::ExternalSubtitle>,
) -> FileRecord {
    let kind = match MediaKind::from_path(&f.path) {
        Some(MediaKind::Audio) => "audio",
        _ => "video",
    };
    let video = probe.and_then(MediaProbe::video);
    FileRecord {
        library_id: folder.library_id,
        folder_id: Some(folder.id),
        path: f.path.display().to_string(),
        size_bytes: f.size,
        modified_at: f.mtime,
        kind: kind.into(),
        container: probe.and_then(|p| p.container.clone()),
        duration_ms: probe.and_then(|p| p.duration_ms),
        bitrate: probe.and_then(|p| p.bitrate),
        width: video.and_then(|v| v.width),
        height: video.and_then(|v| v.height),
        probe_json: probe.and_then(|p| serde_json::to_string(p).ok()),
        streams: probe
            .map(|p| {
                p.streams
                    .iter()
                    .map(|s| StreamRecord {
                        stream_index: s.index,
                        kind: s.kind.as_str().into(),
                        codec: s.codec.clone(),
                        profile: s.profile.clone(),
                        language: s.language.clone(),
                        title: s.title.clone(),
                        width: s.width,
                        height: s.height,
                        frame_rate: s.frame_rate,
                        hdr: s.hdr.clone(),
                        channels: s.channels,
                        channel_layout: s.channel_layout.clone(),
                        sample_rate: s.sample_rate,
                        bit_depth: s.bit_depth,
                        is_default: s.is_default,
                        is_forced: s.is_forced,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        subtitles: subs
            .into_iter()
            .map(|s| SubtitleRecord {
                path: s.path.display().to_string(),
                format: s.format,
                language: s.language,
                is_forced: s.forced,
            })
            .collect(),
    }
}

fn placement(id: Identification) -> ItemPlacement {
    match id {
        Identification::Movie { title, year } => ItemPlacement::Movie { title, year },
        Identification::Episode {
            show,
            year,
            season,
            episode,
            episode_end,
            title,
        } => ItemPlacement::Episode {
            show,
            show_year: year,
            season,
            episode,
            episode_end,
            title,
        },
        Identification::Track {
            artist,
            album,
            title,
            track,
            disc,
            year,
            genre,
        } => ItemPlacement::Track {
            artist,
            album,
            title,
            track,
            disc,
            year,
            genre,
        },
        Identification::Video { title, year } => ItemPlacement::Video { title, year },
    }
}

async fn generate_thumbnails(
    db: &Database,
    paths: &AppPaths,
    library_id: i64,
    options: &ScanOptions,
) -> Result<usize, ScanError> {
    let wanted = db
        .items_without_artwork(library_id, &["movie", "episode", "video"], "thumb")
        .await?;
    let mut made = 0;
    for (item_id, video, duration_ms) in wanted {
        if options.cancel.load(Ordering::Relaxed) {
            break;
        }
        let duration = duration_ms.unwrap_or(0) as f64 / 1000.0;
        // Far enough in to skip intros and black frames.
        let at = if duration > 60.0 {
            duration * 0.1
        } else {
            duration / 3.0
        };
        let relative = format!("cache/thumbnails/{item_id}.jpg");
        let dest = paths.root().join(&relative);
        let input = match (&options.remote, is_remote(&video)) {
            (Some(fs), true) => match fs.stream_url(&video).await {
                Ok(url) => url,
                Err(e) => {
                    tracing::debug!(%video, error = %e, "no stream for a thumbnail");
                    continue;
                }
            },
            (None, true) => continue,
            _ => video.clone(),
        };
        match thumbnail::extract(Path::new(&input), at, 640, &dest).await {
            Ok(()) => {
                db.set_artwork(item_id, "thumb", "generated", &relative, None)
                    .await?;
                made += 1;
            }
            Err(e) => tracing::debug!(%video, error = %e, "thumbnail failed"),
        }
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_samples() {
        assert!(is_sample(Path::new("/m/Film/Sample/film.mkv")));
        assert!(is_sample(Path::new("/m/Film/film-sample.mkv")));
        assert!(!is_sample(Path::new("/m/Film/Samples of Life (2001).mkv")));
    }

    #[test]
    fn cover_art_is_not_the_main_video_stream() {
        // A cover stored as a `video` stream must not supply the file's
        // resolution, or a 600 × 900 JPEG would decide the filters for a
        // 1080p film.
        let json = r#"{"streams":[
            {"index":0,"codec_type":"video","codec_name":"mjpeg","width":600,
             "height":900,"disposition":{"attached_pic":1}},
            {"index":1,"codec_type":"video","codec_name":"h264","width":1920,
             "height":1080,"disposition":{"default":1}}
        ]}"#;
        let probe = kinora_media::probe::parse(json.as_bytes()).unwrap();
        let folder = LibraryFolder {
            id: 1,
            library_id: 1,
            path: "/m/Film".into(),
            last_scanned_at: None,
        };
        let f = Found {
            path: PathBuf::from("/m/Film/Film.2020.mkv"),
            size: 1,
            mtime: 0,
        };
        let record = file_record(&folder, &f, Some(&probe), Vec::new());
        assert_eq!((record.width, record.height), (Some(1920), Some(1080)));
        assert_eq!(record.streams.len(), 2);
        assert_eq!(record.streams[0].kind, "attachment");
        assert_eq!(record.streams[1].kind, "video");
    }
}
