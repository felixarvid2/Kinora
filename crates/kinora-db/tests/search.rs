//! Search across libraries.

use kinora_core::LibraryKind;
use kinora_db::{Database, FileRecord, ItemEdit, ItemPlacement};

async fn place(db: &Database, lib: i64, path: &str, p: ItemPlacement) -> i64 {
    let f = db
        .upsert_file(&FileRecord {
            library_id: lib,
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

fn movie(title: &str) -> ItemPlacement {
    ItemPlacement::Movie {
        title: title.into(),
        year: Some(2001),
    }
}

#[tokio::test]
async fn finds_items_of_every_kind_with_title_matches_first() {
    let db = Database::open_in_memory().await.unwrap();
    let movies = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let tv = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let quiet = place(&db, movies, "/m/quiet.mkv", movie("Quiet Days")).await;
    db.edit_item(
        quiet,
        &ItemEdit {
            overview: Some("A ferry crosses the harbour every morning.".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    place(&db, movies, "/m/hl.mkv", movie("Harbour Lights")).await;
    place(&db, movies, "/m/other.mkv", movie("Paper Satellites")).await;
    place(
        &db,
        tv,
        "/t/hw.s01e01.mkv",
        ItemPlacement::Episode {
            show: "Harbour Watch".into(),
            show_year: None,
            season: 1,
            episode: 1,
            episode_end: None,
            title: Some("Pilot".into()),
        },
    )
    .await;

    let found = db.search("harb", 10).await.unwrap();
    let titles: Vec<(&str, &str)> = found
        .iter()
        .map(|i| (i.kind.as_str(), i.title.as_str()))
        .collect();
    assert!(titles.contains(&("show", "Harbour Watch")), "{titles:?}");
    assert!(
        !titles.iter().any(|(k, _)| *k == "season"),
        "seasons are not search results"
    );
    assert!(!titles.iter().any(|(_, t)| *t == "Paper Satellites"));
    let pos = |t: &str| titles.iter().position(|(_, x)| *x == t).unwrap();
    assert!(
        pos("Harbour Lights") < pos("Quiet Days"),
        "a title match ranks above an overview match: {titles:?}"
    );

    assert_eq!(
        db.search("harbour", 1)
            .await
            .unwrap()
            .iter()
            .filter(|i| i.kind == "movie")
            .count(),
        1,
        "per-kind limit"
    );
    assert!(db.search("  ", 10).await.unwrap().is_empty());
    assert!(
        db.search("\"; DROP", 10).await.unwrap().is_empty(),
        "query text is never SQL"
    );
}
