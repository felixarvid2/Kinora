//! Library folders on network shares, through a stand-in [`RemoteFs`] that
//! serves a local folder under an `smb://` address (the Samba test in
//! `kinora-network` covers the real client).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use kinora_core::remote::{BoxFuture, RemoteEntry, RemoteFs};
use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, ItemQuery};
use kinora_library::{ScanOptions, mirror_dir, scan_library};

const ROOT: &str = "smb://nas.test/media";

struct FakeShare {
    dir: PathBuf,
    online: AtomicBool,
}

impl FakeShare {
    fn local(&self, uri: &str) -> std::io::Result<PathBuf> {
        if !self.online.load(Ordering::SeqCst) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "the server cannot be reached",
            ));
        }
        let rest = uri
            .strip_prefix(ROOT)
            .ok_or_else(|| std::io::Error::other("outside the share"))?;
        Ok(self.dir.join(rest.trim_start_matches('/')))
    }
}

impl RemoteFs for FakeShare {
    fn list<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<Vec<RemoteEntry>>> {
        Box::pin(async move {
            let mut out = vec![];
            for e in std::fs::read_dir(self.local(uri)?)? {
                let e = e?;
                let meta = e.metadata()?;
                out.push(RemoteEntry {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: meta.is_dir(),
                    size: meta.len(),
                    modified: meta
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64),
                });
            }
            Ok(out)
        })
    }
    fn read<'a>(&'a self, uri: &'a str, limit: u64) -> BoxFuture<'a, std::io::Result<Vec<u8>>> {
        Box::pin(async move {
            let bytes = std::fs::read(self.local(uri)?)?;
            if bytes.len() as u64 > limit {
                return Err(std::io::Error::other("too large"));
            }
            Ok(bytes)
        })
    }
    fn stream_url<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<String>> {
        Box::pin(async move { Ok(self.local(uri)?.display().to_string()) })
    }
}

fn make_video(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
        ])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn poster(path: &Path) {
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=teal:size=200x300",
            "-frames:v",
            "1",
        ])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

#[tokio::test]
async fn share_folders_scan_mirror_and_survive_going_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let share = tmp.path().join("share");
    let film = share.join("Movies/Harbour Lights (2019)");
    make_video(&film.join("Harbour Lights (2019).mkv"));
    poster(&film.join("poster.jpg"));
    std::fs::write(
        film.join("Harbour Lights (2019).en.srt"),
        "1\n00:00:00,000 --> 00:00:01,000\nHi\n",
    )
    .unwrap();
    std::fs::write(film.join("movie.nfo"), "<movie><title>Harbour Lights</title><plot>A lighthouse keeper's last winter.</plot></movie>").unwrap();
    std::fs::write(share.join("Movies/notes.txt"), "not media").unwrap();
    std::fs::create_dir_all(share.join("Movies/@eaDir")).unwrap();
    make_video(&share.join("Movies/@eaDir/Thumb (2000).mkv"));

    let paths = AppPaths::at(tmp.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open(&paths.database()).await.unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap();
    let folder = db
        .add_library_folder(lib.id, &format!("{ROOT}/Movies"))
        .await
        .unwrap();
    let fake = Arc::new(FakeShare {
        dir: share.clone(),
        online: AtomicBool::new(true),
    });
    let opts = ScanOptions {
        generate_thumbnails: true,
        remote: Some(fake.clone()),
        ..Default::default()
    };

    let r = scan_library(&db, &paths, lib.id, &opts, &|_| {})
        .await
        .unwrap();
    assert_eq!(
        (r.added, r.errors.len(), r.nfo_files, r.local_artwork),
        (1, 0, 1, 1),
        "{r:?}"
    );
    let items = db
        .list_items(&ItemQuery {
            library_id: Some(lib.id),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    let detail = db.item_detail(items[0].id).await.unwrap();
    assert_eq!(
        detail.summary.overview.as_deref(),
        Some("A lighthouse keeper's last winter.")
    );
    assert!(
        detail
            .summary
            .poster
            .as_deref()
            .is_some_and(|p| p.starts_with("cache/artwork/local/"))
    );
    let file = &detail.files[0];
    assert_eq!(
        file.file.path,
        format!("{ROOT}/Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv")
    );
    assert!(
        file.file.duration_ms.is_some_and(|d| d > 1500),
        "probed through the stream URL"
    );
    // Subtitles are loaded from the mirror, a local file.
    let mirror = mirror_dir(&paths, folder.id);
    assert_eq!(
        PathBuf::from(&file.subtitles[0].path),
        mirror.join("Harbour Lights (2019)/Harbour Lights (2019).en.srt")
    );
    assert!(mirror.join("Harbour Lights (2019)/movie.nfo").is_file());
    assert!(
        !mirror.join("notes.txt").exists(),
        "only NFO, image and subtitle files are copied"
    );

    // Unchanged on a rescan; a deleted sidecar leaves the mirror too.
    std::fs::remove_file(film.join("Harbour Lights (2019).en.srt")).unwrap();
    let r = scan_library(&db, &paths, lib.id, &opts, &|_| {})
        .await
        .unwrap();
    assert_eq!((r.added, r.unchanged, r.missing), (0, 1, 0), "{r:?}");
    assert!(
        !mirror
            .join("Harbour Lights (2019)/Harbour Lights (2019).en.srt")
            .exists()
    );

    // Offline: the share cannot be read, files are flagged missing and the
    // item stays with its metadata.
    fake.online.store(false, Ordering::SeqCst);
    let r = scan_library(&db, &paths, lib.id, &opts, &|_| {})
        .await
        .unwrap();
    assert_eq!(
        (r.missing, r.errors.len(), r.removed_items),
        (1, 1, 0),
        "{r:?}"
    );
    let items = db
        .list_items(&ItemQuery {
            library_id: Some(lib.id),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(items.len() == 1 && items[0].missing && items[0].overview.is_some());
    assert!(
        mirror.join("Harbour Lights (2019)/movie.nfo").is_file(),
        "the mirror is kept while offline"
    );

    // Back online: restored without probing again.
    fake.online.store(true, Ordering::SeqCst);
    let r = scan_library(&db, &paths, lib.id, &opts, &|_| {})
        .await
        .unwrap();
    assert_eq!((r.restored, r.added, r.missing), (1, 0, 0), "{r:?}");

    // Without network access the folder counts as unreachable.
    let r = scan_library(&db, &paths, lib.id, &ScanOptions::default(), &|_| {})
        .await
        .unwrap();
    assert_eq!((r.missing, r.errors.len()), (1, 1), "{r:?}");
}
