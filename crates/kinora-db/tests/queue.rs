//! What gets queued when an item is played.

use kinora_core::LibraryKind;
use kinora_db::{Database, FileRecord, ItemPlacement};

async fn place(db: &Database, lib: i64, folder: i64, path: &str, p: ItemPlacement) -> i64 {
    let f = db
        .upsert_file(&FileRecord {
            library_id: lib,
            folder_id: Some(folder),
            path: path.into(),
            size_bytes: 1,
            modified_at: 1,
            kind: "video".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    db.place_file(lib, f, &p).await.unwrap()
}

fn ep(s: i32, e: i32) -> ItemPlacement {
    ItemPlacement::Episode {
        show: "Harbour Watch".into(),
        show_year: None,
        season: s,
        episode: e,
        episode_end: None,
        title: None,
    }
}

fn track(album: &str, year: i32, disc: Option<i32>, n: i32, title: &str) -> ItemPlacement {
    ItemPlacement::Track {
        artist: "The Lanterns".into(),
        album: album.into(),
        title: title.into(),
        track: Some(n),
        disc,
        year: Some(year),
        genre: None,
    }
}

async fn setup(kind: LibraryKind) -> (Database, i64, i64) {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("L", kind).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    (db, lib, folder)
}

fn titles(rows: &[kinora_db::QueueRow]) -> Vec<String> {
    rows.iter()
        .map(|r| r.subtitle().unwrap_or_default())
        .collect()
}

#[tokio::test]
async fn an_episode_queues_the_rest_of_its_show_in_order() {
    let (db, lib, folder) = setup(LibraryKind::Tv).await;
    // Added out of order, with specials (season 0).
    let s2e1 = place(&db, lib, folder, "/m/s2e1.mkv", ep(2, 1)).await;
    let s1e2 = place(&db, lib, folder, "/m/s1e2.mkv", ep(1, 2)).await;
    place(&db, lib, folder, "/m/s0e1.mkv", ep(0, 1)).await;
    let s1e1 = place(&db, lib, folder, "/m/s1e1.mkv", ep(1, 1)).await;
    place(&db, lib, folder, "/m/s1e10.mkv", ep(1, 10)).await;

    let (rows, start) = db.queue_for_item(s1e2).await.unwrap();
    assert_eq!(
        titles(&rows),
        [
            "Harbour Watch · S01E01",
            "Harbour Watch · S01E02",
            "Harbour Watch · S01E10",
            "Harbour Watch · S02E01",
            "Harbour Watch · S00E01",
        ]
    );
    assert_eq!(start, 1);
    assert_eq!(rows[1].path, "/m/s1e2.mkv");

    // A season queues only its own episodes; the show starts at the top.
    let season2 = db.item_detail(s2e1).await.unwrap().ancestors[1].id;
    let (rows, start) = db.queue_for_item(season2).await.unwrap();
    assert_eq!((rows.len(), start), (1, 0));
    let show = db.item_detail(s1e1).await.unwrap().ancestors[0].id;
    let (rows, start) = db.queue_for_item(show).await.unwrap();
    assert_eq!((rows.len(), start, rows[0].item_id), (5, 0, s1e1));
}

#[tokio::test]
async fn albums_play_by_disc_and_track_and_artists_by_year() {
    let (db, lib, folder) = setup(LibraryKind::Music).await;
    let b2 = place(
        &db,
        lib,
        folder,
        "/m/b2.flac",
        track("Second", 2012, None, 2, "B2"),
    )
    .await;
    place(
        &db,
        lib,
        folder,
        "/m/d2t1.flac",
        track("First", 2009, Some(2), 1, "D2T1"),
    )
    .await;
    place(
        &db,
        lib,
        folder,
        "/m/d1t2.flac",
        track("First", 2009, Some(1), 2, "D1T2"),
    )
    .await;
    place(
        &db,
        lib,
        folder,
        "/m/b1.flac",
        track("Second", 2012, None, 1, "B1"),
    )
    .await;
    let d1t1 = place(
        &db,
        lib,
        folder,
        "/m/d1t1.flac",
        track("First", 2009, Some(1), 1, "D1T1"),
    )
    .await;

    let names =
        |rows: &[kinora_db::QueueRow]| rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>();
    let (rows, start) = db.queue_for_item(b2).await.unwrap();
    assert_eq!((names(&rows), start), (vec!["B1".into(), "B2".into()], 1));
    assert_eq!(rows[0].subtitle().as_deref(), Some("The Lanterns"));

    let artist = db.item_detail(d1t1).await.unwrap().ancestors[0].id;
    let (rows, _) = db.queue_for_item(artist).await.unwrap();
    assert_eq!(names(&rows), ["D1T1", "D1T2", "D2T1", "B1", "B2"]);
}

#[tokio::test]
async fn movies_play_alone_and_missing_files_are_skipped() {
    let (db, lib, folder) = setup(LibraryKind::Tv).await;
    let movie = place(
        &db,
        lib,
        folder,
        "/m/film.mkv",
        ItemPlacement::Movie {
            title: "Film".into(),
            year: Some(2001),
        },
    )
    .await;
    let (rows, start) = db.queue_for_item(movie).await.unwrap();
    assert_eq!(
        (rows.len(), start, rows[0].path.as_str()),
        (1, 0, "/m/film.mkv")
    );

    let e1 = place(&db, lib, folder, "/m/e1.mkv", ep(1, 1)).await;
    place(&db, lib, folder, "/m/e2.mkv", ep(1, 2)).await;
    sqlx::query("UPDATE media_files SET missing_since = 1 WHERE path = '/m/e2.mkv'")
        .execute(db.pool())
        .await
        .unwrap();
    let (rows, _) = db.queue_for_item(e1).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(db.queue_for_item(999).await.is_err());
}

#[tokio::test]
async fn downloaded_subtitles_are_remembered_per_location() {
    let db = kinora_db::Database::open_in_memory().await.unwrap();
    assert!(
        db.downloaded_subtitles("/m/a.mkv")
            .await
            .unwrap()
            .is_empty()
    );
    db.remember_subtitle("/m/a.mkv", "/c/one.en.srt")
        .await
        .unwrap();
    db.remember_subtitle("/m/b.mkv", "/c/other.srt")
        .await
        .unwrap();
    db.remember_subtitle("/m/a.mkv", "/c/two.sv.srt")
        .await
        .unwrap();
    // Remembering one again does not duplicate it.
    db.remember_subtitle("/m/a.mkv", "/c/two.sv.srt")
        .await
        .unwrap();
    let found = db.downloaded_subtitles("/m/a.mkv").await.unwrap();
    assert_eq!(found.len(), 2);
    assert!(found.contains(&"/c/one.en.srt".to_string()));
    assert!(found.contains(&"/c/two.sv.srt".to_string()));
    assert_eq!(
        db.downloaded_subtitles("/m/b.mkv").await.unwrap(),
        ["/c/other.srt"]
    );
}
