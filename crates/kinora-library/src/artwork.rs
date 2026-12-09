//! Artwork stored next to the media: `poster.jpg`, `folder.jpg`,
//! `cover.jpg`, `fanart.jpg`, `<file>-poster.jpg`, `season01-poster.jpg`
//! and the like, using the names Kodi, Plex and Jellyfin also read.
//!
//! Local images win over downloaded ones: they are what the user put there.
//! They are copied into the artwork cache so the webview only ever reads
//! from the data directory, and copied again only when the file changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use kinora_core::AppPaths;
use kinora_db::{ArtworkSource, Database, DbResult};

const IMAGE_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// The largest image that is used, and the most of one that is copied. A
/// hostile library can hold a file named `poster.jpg` of any size, and a
/// poster is at most a few megabytes.
const MAX_ARTWORK_BYTES: u64 = 32 * 1024 * 1024;

/// How many entries of one folder are looked at. Past this, a folder is not
/// an album's or a film's folder but a dump of files.
const MAX_FILES_PER_FOLDER: usize = 5_000;

/// One image to use for one item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Found {
    pub item_id: i64,
    pub kind: &'static str,
    pub path: PathBuf,
}

/// Names (without extension) to look for, best first.
const MOVIE_POSTER: [&str; 4] = ["poster", "folder", "cover", "movie"];
const BACKDROP: [&str; 4] = ["fanart", "backdrop", "background", "art"];
const SHOW_POSTER: [&str; 4] = ["poster", "folder", "show", "cover"];
const SEASON_POSTER: [&str; 3] = ["poster", "folder", "cover"];
const ALBUM_COVER: [&str; 4] = ["cover", "folder", "front", "album"];
const ARTIST_POSTER: [&str; 3] = ["artist", "folder", "poster"];

/// Image files of a directory by lower-case stem, read once per directory.
#[derive(Default)]
struct DirIndex(HashMap<PathBuf, HashMap<String, PathBuf>>);

impl DirIndex {
    fn find(&mut self, dir: &Path, stems: &[&str]) -> Option<PathBuf> {
        let images = self
            .0
            .entry(dir.to_path_buf())
            .or_insert_with(|| index_dir(dir));
        stems
            .iter()
            .find_map(|s| images.get(&s.to_lowercase()).cloned())
    }
}

/// Read at most `MAX_FILES_PER_FOLDER` entries, and keep an image only when
/// it is a regular file of a sensible size with the first bytes of a real
/// image. A text file or a folder named `poster.jpg` is not artwork.
fn index_dir(dir: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let entries = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(MAX_FILES_PER_FOLDER);
    for entry in entries {
        let path = entry.path();
        let is_image = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
        if !is_image {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_ARTWORK_BYTES {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !looks_like_image(&path) {
            continue;
        }
        // jpg before png when both exist: read_dir order is arbitrary.
        map.entry(stem.to_lowercase())
            .and_modify(|p: &mut PathBuf| {
                if path < *p {
                    *p = path.clone();
                }
            })
            .or_insert(path);
    }
    map
}

/// Whether the first bytes are a JPEG, PNG or WebP header. At most 12 bytes
/// of the file are read, so a huge or special file is cheap to refuse.
fn looks_like_image(path: &Path) -> bool {
    use std::io::Read;

    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 12];
    let mut len = 0;
    while len < head.len() {
        match file.read(&mut head[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    let head = &head[..len];
    head.starts_with(&[0xFF, 0xD8, 0xFF])
        || head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        || (head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP")
}

/// Copy at most `MAX_ARTWORK_BYTES`, into a temporary name renamed only
/// when the whole image was written. A file that grew after it was listed is
/// refused instead of filling the cache and the disk.
async fn copy_capped(from: &Path, to: &Path) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let copied = async {
        let mut body = tokio::fs::File::open(from)
            .await?
            .take(MAX_ARTWORK_BYTES + 1);
        let mut dest = tokio::fs::File::create(&part).await?;
        let copied = tokio::io::copy(&mut body, &mut dest).await?;
        dest.flush().await?;
        if copied > MAX_ARTWORK_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "image larger than the artwork cap",
            ));
        }
        // Windows will not rename over an image stored before.
        if tokio::fs::try_exists(to).await.unwrap_or(false) {
            let _ = tokio::fs::remove_file(to).await;
        }
        tokio::fs::rename(&part, to).await
    }
    .await;
    if copied.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    copied
}

pub(crate) fn is_season_dir(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("season")
        || n.starts_with("series")
        || n.starts_with("staffel")
        || n.starts_with("säsong")
        || n == "specials"
        || (n.len() <= 4
            && n.starts_with('s')
            && n[1..].chars().all(|c| c.is_ascii_digit())
            && n.len() > 1)
}

pub(crate) fn is_disc_dir(name: &str) -> bool {
    let n = name.to_lowercase().replace([' ', '_', '-', '.'], "");
    ["cd", "disc", "disk"].iter().any(|p| {
        n.strip_prefix(p)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
    })
}

pub(crate) fn name_of(dir: &Path) -> &str {
    dir.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// Work out which local images belong to which items. Pure apart from
/// reading directory listings; never looks above a library folder.
pub fn find_local_artwork(sources: &[ArtworkSource], roots: &[PathBuf]) -> Vec<Found> {
    let is_root = |d: &Path| roots.iter().any(|r| r == d) || d.parent().is_none();
    // A movie folder holding several movies is a category folder: its
    // folder.jpg belongs to none of them.
    let mut movies_per_dir: HashMap<PathBuf, usize> = HashMap::new();
    for s in sources
        .iter()
        .filter(|s| s.kind == "movie" || s.kind == "video")
    {
        if let Some(d) = Path::new(&s.path).parent() {
            *movies_per_dir.entry(d.to_path_buf()).or_default() += 1;
        }
    }
    let mut dirs = DirIndex::default();
    let mut done: HashSet<(i64, &'static str)> = HashSet::new();
    let mut out = Vec::new();
    let mut push =
        |out: &mut Vec<Found>, item_id: i64, kind: &'static str, path: Option<PathBuf>| {
            if let Some(path) = path
                && done.insert((item_id, kind))
            {
                out.push(Found {
                    item_id,
                    kind,
                    path,
                });
            }
        };

    for s in sources {
        let file = Path::new(&s.path);
        let (Some(dir), Some(stem)) = (file.parent(), file.file_stem().and_then(|s| s.to_str()))
        else {
            continue;
        };
        let own = |suffix: &str| format!("{stem}-{suffix}");
        match s.kind.as_str() {
            "movie" | "video" => {
                let dedicated = !is_root(dir) && movies_per_dir.get(dir) == Some(&1);
                let mut poster = vec![own("poster"), stem.to_string()];
                let mut backdrop = vec![own("fanart"), own("backdrop")];
                if dedicated {
                    poster.extend(MOVIE_POSTER.map(String::from));
                    backdrop.extend(BACKDROP.map(String::from));
                }
                let poster: Vec<&str> = poster.iter().map(String::as_str).collect();
                let backdrop: Vec<&str> = backdrop.iter().map(String::as_str).collect();
                push(&mut out, s.item_id, "poster", dirs.find(dir, &poster));
                push(&mut out, s.item_id, "backdrop", dirs.find(dir, &backdrop));
            }
            "episode" => {
                push(
                    &mut out,
                    s.item_id,
                    "thumb",
                    dirs.find(dir, &[&own("thumb"), stem]),
                );
                let season_dir = is_season_dir(name_of(dir)).then_some(dir);
                let show_dir = season_dir.and_then(Path::parent).unwrap_or(dir);
                if let Some((season_id, _)) = &s.parent {
                    if let Some(sd) = season_dir {
                        push(
                            &mut out,
                            *season_id,
                            "poster",
                            dirs.find(sd, &SEASON_POSTER),
                        );
                    }
                    if !is_root(show_dir) {
                        let named = match s.parent_season {
                            Some(0) => "season-specials-poster".to_string(),
                            Some(n) => format!("season{n:02}-poster"),
                            None => String::new(),
                        };
                        if !named.is_empty() {
                            push(
                                &mut out,
                                *season_id,
                                "poster",
                                dirs.find(show_dir, &[&named]),
                            );
                        }
                    }
                }
                if let Some((show_id, _)) = &s.grandparent
                    && !is_root(show_dir)
                {
                    push(
                        &mut out,
                        *show_id,
                        "poster",
                        dirs.find(show_dir, &SHOW_POSTER),
                    );
                    push(
                        &mut out,
                        *show_id,
                        "backdrop",
                        dirs.find(show_dir, &BACKDROP),
                    );
                }
            }
            "track" => {
                let album_dir = if is_disc_dir(name_of(dir)) {
                    dir.parent().unwrap_or(dir)
                } else {
                    dir
                };
                if is_root(album_dir) {
                    continue;
                }
                if let Some((album_id, _)) = &s.parent {
                    push(
                        &mut out,
                        *album_id,
                        "cover",
                        dirs.find(album_dir, &ALBUM_COVER),
                    );
                }
                if let (Some((artist_id, _)), Some(artist_dir)) =
                    (&s.grandparent, album_dir.parent())
                    && !is_root(artist_dir)
                {
                    push(
                        &mut out,
                        *artist_id,
                        "poster",
                        dirs.find(artist_dir, &ARTIST_POSTER),
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// Fingerprint stored as the artwork's `remote_url`, so an unchanged file
/// is not copied again.
fn fingerprint(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("file://{}#{mtime}-{}", path.display(), meta.len()))
}

/// Find local artwork for a library and copy what is new or changed into
/// the cache. Returns how many images were stored.
pub async fn apply_local_artwork(
    db: &Database,
    paths: &AppPaths,
    library_id: i64,
    roots: Vec<PathBuf>,
    mirrors: &crate::remote::Mirrors,
) -> DbResult<usize> {
    let mut sources = db.artwork_sources(library_id).await?;
    crate::remote::localise(&mut sources, mirrors);
    let found = tokio::task::spawn_blocking(move || find_local_artwork(&sources, &roots))
        .await
        .unwrap_or_default();
    let dir = paths.artwork_cache().join("local");
    let mut stored = 0;
    for f in found {
        let Some(print) = fingerprint(&f.path) else {
            continue;
        };
        match db.selected_artwork(f.item_id, f.kind).await? {
            Some(a) if a.source == "user" => continue,
            Some(a)
                if a.source == "local"
                    && a.remote_url.as_deref() == Some(print.as_str())
                    && a.local_path
                        .as_deref()
                        .is_some_and(|p| paths.root().join(p).is_file()) =>
            {
                continue;
            }
            _ => {}
        }
        let ext = f
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| "jpg".into());
        let name = format!("{}-{}.{ext}", f.item_id, f.kind);
        if let Err(e) = tokio::fs::create_dir_all(&dir).await {
            tracing::warn!(error = %e, "cannot create the artwork cache");
            return Ok(stored);
        }
        match copy_capped(&f.path, &dir.join(&name)).await {
            Ok(()) => {
                let relative = format!("cache/artwork/local/{name}");
                db.set_artwork(f.item_id, f.kind, "local", &relative, Some(&print))
                    .await?;
                stored += 1;
            }
            Err(e) => {
                tracing::debug!(path = %f.path.display(), error = %e, "copying local artwork failed")
            }
        }
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first bytes of a real JPEG, so a file named `.jpg` is one.
    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];

    fn write_bytes(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn touch(p: &Path) {
        write_bytes(p, JPEG);
    }

    /// A file of `len` bytes without writing them (on Unix).
    #[cfg(unix)]
    fn sparse(p: &Path, len: u64) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let file = std::fs::File::create(p).unwrap();
        file.set_len(len).unwrap();
    }

    fn src(
        item_id: i64,
        kind: &str,
        path: &Path,
        parent: Option<(i64, &str)>,
        season: Option<i64>,
        grand: Option<(i64, &str)>,
    ) -> ArtworkSource {
        ArtworkSource {
            item_id,
            kind: kind.into(),
            path: path.to_string_lossy().into_owned(),
            parent: parent.map(|(i, k)| (i, k.into())),
            parent_season: season,
            grandparent: grand.map(|(i, k)| (i, k.into())),
        }
    }

    fn names(found: &[Found], root: &Path) -> Vec<(i64, &'static str, String)> {
        let mut v: Vec<_> = found
            .iter()
            .map(|f| {
                (
                    f.item_id,
                    f.kind,
                    // With `/` on every system, so one expectation fits.
                    f.path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                )
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn finds_movie_show_season_and_album_art() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        let movies = r.join("Movies");
        let tv = r.join("TV");
        let music = r.join("Music");
        // A movie in its own folder, and two loose movies in the root.
        touch(&movies.join("Heat (1995)/Heat (1995).mkv"));
        touch(&movies.join("Heat (1995)/Folder.JPG"));
        touch(&movies.join("Heat (1995)/fanart.png"));
        touch(&movies.join("Loose.mkv"));
        touch(&movies.join("Loose-poster.jpg"));
        touch(&movies.join("Other.mkv"));
        touch(&movies.join("folder.jpg")); // belongs to no movie
        // A show with a season folder and season art in the show folder.
        touch(&tv.join("Show/Season 01/Show.S01E01.mkv"));
        touch(&tv.join("Show/Season 01/Show.S01E01-thumb.jpg"));
        touch(&tv.join("Show/poster.jpg"));
        touch(&tv.join("Show/season01-poster.jpg"));
        touch(&tv.join("Show/backdrop.jpg"));
        // An album split into discs, inside an artist folder.
        touch(&music.join("Artist/Album/CD1/01 Song.flac"));
        touch(&music.join("Artist/Album/cover.jpg"));
        touch(&music.join("Artist/artist.jpg"));
        let sources = vec![
            src(
                1,
                "movie",
                &movies.join("Heat (1995)/Heat (1995).mkv"),
                None,
                None,
                None,
            ),
            src(2, "movie", &movies.join("Loose.mkv"), None, None, None),
            src(3, "movie", &movies.join("Other.mkv"), None, None, None),
            src(
                10,
                "episode",
                &tv.join("Show/Season 01/Show.S01E01.mkv"),
                Some((11, "season")),
                Some(1),
                Some((12, "show")),
            ),
            src(
                20,
                "track",
                &music.join("Artist/Album/CD1/01 Song.flac"),
                Some((21, "album")),
                None,
                Some((22, "artist")),
            ),
        ];
        let roots = vec![movies.clone(), tv.clone(), music.clone()];
        let found = find_local_artwork(&sources, &roots);
        assert_eq!(
            names(&found, r),
            vec![
                (1, "backdrop", "Movies/Heat (1995)/fanart.png".into()),
                (1, "poster", "Movies/Heat (1995)/Folder.JPG".into()),
                (2, "poster", "Movies/Loose-poster.jpg".into()),
                (
                    10,
                    "thumb",
                    "TV/Show/Season 01/Show.S01E01-thumb.jpg".into()
                ),
                (11, "poster", "TV/Show/season01-poster.jpg".into()),
                (12, "backdrop", "TV/Show/backdrop.jpg".into()),
                (12, "poster", "TV/Show/poster.jpg".into()),
                (21, "cover", "Music/Artist/Album/cover.jpg".into()),
                (22, "poster", "Music/Artist/artist.jpg".into()),
            ]
        );
    }

    #[test]
    fn season_folder_art_beats_named_season_art_and_roots_are_never_used() {
        let t = tempfile::tempdir().unwrap();
        let tv = t.path().join("TV");
        touch(&tv.join("Show/S02/Show.S02E01.mkv"));
        touch(&tv.join("Show/S02/folder.jpg"));
        touch(&tv.join("Show/season02-poster.jpg"));
        // An episode straight in the library root: the root's poster is not the show's.
        touch(&tv.join("Flat.S01E01.mkv"));
        touch(&tv.join("poster.jpg"));
        let sources = vec![
            src(
                1,
                "episode",
                &tv.join("Show/S02/Show.S02E01.mkv"),
                Some((2, "season")),
                Some(2),
                Some((3, "show")),
            ),
            src(
                4,
                "episode",
                &tv.join("Flat.S01E01.mkv"),
                Some((5, "season")),
                Some(1),
                Some((6, "show")),
            ),
        ];
        let found = find_local_artwork(&sources, std::slice::from_ref(&tv));
        assert_eq!(
            names(&found, t.path()),
            vec![(2, "poster", "TV/Show/S02/folder.jpg".into())]
        );
    }

    #[test]
    fn hostile_files_beside_a_movie_are_not_artwork() {
        let t = tempfile::tempdir().unwrap();
        let movies = t.path().join("Movies");
        let film = movies.join("Heat (1995)");
        touch(&film.join("Heat (1995).mkv"));
        // An empty image, a text file with an image name and a folder with one.
        write_bytes(&film.join("poster.jpg"), b"");
        write_bytes(&film.join("folder.jpg"), b"this is not an image");
        std::fs::create_dir_all(film.join("cover.jpg")).unwrap();
        write_bytes(&film.join("movie.jpg"), b"not an image either");
        // A 2 GB image: sparse on Unix, so the test writes nothing, with a
        // JPEG header so only the size can refuse it.
        #[cfg(unix)]
        {
            use std::io::Write;
            let huge = film.join("backdrop.png");
            sparse(&huge, 2 * 1024 * 1024 * 1024);
            std::fs::OpenOptions::new()
                .write(true)
                .open(&huge)
                .unwrap()
                .write_all(JPEG)
                .unwrap();
        }
        let sources = vec![src(
            1,
            "movie",
            &film.join("Heat (1995).mkv"),
            None,
            None,
            None,
        )];
        let found = find_local_artwork(&sources, std::slice::from_ref(&movies));
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_real_image_wins_over_a_hostile_one_with_a_better_name() {
        let t = tempfile::tempdir().unwrap();
        let movies = t.path().join("Movies");
        let film = movies.join("Heat (1995)");
        touch(&film.join("Heat (1995).mkv"));
        // `poster.jpg` is looked for first but is a text file.
        write_bytes(&film.join("poster.jpg"), b"not an image");
        write_bytes(&film.join("folder.jpg"), JPEG);
        let sources = vec![src(
            1,
            "movie",
            &film.join("Heat (1995).mkv"),
            None,
            None,
            None,
        )];
        let found = find_local_artwork(&sources, std::slice::from_ref(&movies));
        assert_eq!(
            names(&found, t.path()),
            vec![(1, "poster", "Movies/Heat (1995)/folder.jpg".into())]
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_image_at_the_size_cap_is_used_and_one_over_it_is_not() {
        use std::io::Write;

        let t = tempfile::tempdir().unwrap();
        let movies = t.path().join("Movies");
        let film = movies.join("Heat (1995)");
        touch(&film.join("Heat (1995).mkv"));
        // An image of exactly the cap is used, one byte more is not; both
        // are sparse, and both start with a JPEG header so only the size
        // decides.
        let okay = film.join("poster.jpg");
        sparse(&okay, MAX_ARTWORK_BYTES);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&okay)
            .unwrap()
            .write_all(JPEG)
            .unwrap();
        let too_big = film.join("backdrop.jpg");
        sparse(&too_big, MAX_ARTWORK_BYTES + 1);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&too_big)
            .unwrap()
            .write_all(JPEG)
            .unwrap();
        let sources = vec![src(
            1,
            "movie",
            &film.join("Heat (1995).mkv"),
            None,
            None,
            None,
        )];
        let found = find_local_artwork(&sources, std::slice::from_ref(&movies));
        assert_eq!(
            names(&found, t.path()),
            vec![(1, "poster", "Movies/Heat (1995)/poster.jpg".into())]
        );
    }

    #[test]
    fn at_most_max_files_per_folder_are_looked_at() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("Ocean of files");
        for i in 0..MAX_FILES_PER_FOLDER + 100 {
            touch(&dir.join(format!("extra{i:05}.jpg")));
        }
        let images = index_dir(&dir);
        assert_eq!(images.len(), MAX_FILES_PER_FOLDER);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn copying_stops_at_the_size_cap() {
        let t = tempfile::tempdir().unwrap();
        let from = t.path().join("poster.jpg");
        sparse(&from, MAX_ARTWORK_BYTES + 1);
        let to = t.path().join("cache/1-poster.jpg");
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        let err = copy_capped(&from, &to).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData, "{err}");
        assert!(!to.exists());
        let part = t.path().join("cache/1-poster.jpg.part");
        assert!(!part.exists(), "the partial file is removed");
    }

    #[tokio::test]
    async fn a_small_image_is_copied_whole() {
        let t = tempfile::tempdir().unwrap();
        let from = t.path().join("poster.jpg");
        write_bytes(&from, JPEG);
        let to = t.path().join("cache/1-poster.jpg");
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        copy_capped(&from, &to).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), JPEG);
        assert!(!t.path().join("cache/1-poster.jpg.part").exists());
    }

    #[tokio::test]
    async fn a_changed_image_replaces_the_one_stored_before() {
        let t = tempfile::tempdir().unwrap();
        let from = t.path().join("poster.jpg");
        write_bytes(&from, JPEG);
        let to = t.path().join("cache/1-poster.jpg");
        write_bytes(&to, b"the image from the scan before");
        copy_capped(&from, &to).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), JPEG);
    }

    #[test]
    fn folder_name_helpers() {
        assert!(is_season_dir("Season 1") && is_season_dir("S01") && is_season_dir("Specials"));
        assert!(!is_season_dir("Show") && !is_season_dir("Sopranos"));
        assert!(is_disc_dir("CD1") && is_disc_dir("Disc 2") && is_disc_dir("disk-3"));
        assert!(!is_disc_dir("Discovery") && !is_disc_dir("CD"));
    }
}
