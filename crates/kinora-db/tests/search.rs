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

/// Fails when the index and the columns it indexes disagree, which is how a
/// trigger that inserts or deletes the wrong text shows up.
async fn integrity_is_intact(db: &Database) -> bool {
    sqlx::query("INSERT INTO media_items_fts(media_items_fts) VALUES('integrity-check')")
        .execute(db.pool())
        .await
        .is_ok()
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

/// Titles with the letters `unicode61 remove_diacritics 2` keeps as letters
/// of their own, and the queries that must find each of them: without the
/// letters, with them, and in upper case.
const FOLDED: &[(&str, &[&str])] = &[
    ("Søren", &["soren", "Søren", "SØREN", "sø"]),
    ("Straße", &["strasse", "Straße", "STRASSE", "stra"]),
    ("Ærøskøbing", &["aeroskobing", "Ærøskøbing", "AE"]),
    ("Œuvre", &["oeuvre", "Œuvre"]),
    ("Þingvellir", &["thingvellir", "Þingvellir"]),
    ("Đakovo", &["dakovo", "Đakovo"]),
    ("Łódź", &["lodz", "Łódź", "LODZ"]),
    ("Ħal Saflieni", &["hal saflieni", "Ħal Saflieni"]),
    ("Kılıç", &["kilic", "Kılıç", "KILIC"]),
    ("Amélie", &["amelie", "Amélie"]),
    ("Ålder", &["alder", "Ålder"]),
    ("Ñandú", &["nandu", "Ñandú"]),
    ("Dvořák", &["dvorak", "Dvořák"]),
    ("Škoda", &["skoda", "Škoda"]),
];

#[tokio::test]
async fn finds_titles_without_their_accents_or_case() {
    let db = Database::open_in_memory().await.unwrap();
    let movies = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    for (i, (title, _)) in FOLDED.iter().enumerate() {
        place(&db, movies, &format!("/m/{i}.mkv"), movie(title)).await;
    }
    for (title, queries) in FOLDED {
        for query in *queries {
            let found = db.search(query, 10).await.unwrap();
            let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
            assert_eq!(titles, [*title], "{query} should find {title}");
        }
    }
}

#[tokio::test]
async fn folds_every_column_and_keeps_the_index_in_step_on_edit_and_delete() {
    let db = Database::open_in_memory().await.unwrap();
    let movies = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let id = place(&db, movies, "/m/fjord.mkv", movie("Fjord")).await;
    db.edit_item(
        id,
        &ItemEdit {
            title: Some("Søren".into()),
            original_title: Some("Søren Kierkegaard".into()),
            overview: Some("En flamsk forfatter i København".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // The title, the original title and the overview, each through a query
    // with the folded letters and one without them.
    for query in ["soren", "Søren"] {
        assert_eq!(db.search(query, 10).await.unwrap()[0].title, "Søren");
    }
    assert_eq!(
        db.search("kierkegaard", 10).await.unwrap()[0].title,
        "Søren"
    );
    assert_eq!(db.search("flamsk", 10).await.unwrap()[0].title, "Søren");

    // An edit removes the old text from the index: the folded delete and the
    // folded insert must agree with it, or FTS5 reports a corrupt index.
    db.edit_item(
        id,
        &ItemEdit {
            title: Some("Bjørn".into()),
            original_title: Some("Bjørn Bjørnsson".into()),
            overview: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(integrity_is_intact(&db).await);
    assert!(db.search("soren", 10).await.unwrap().is_empty());
    assert_eq!(db.search("bjorn", 10).await.unwrap()[0].id, id);
    assert_eq!(db.search("flamsk", 10).await.unwrap()[0].id, id);

    sqlx::query("DELETE FROM media_items WHERE id = ?")
        .bind(id)
        .execute(db.pool())
        .await
        .unwrap();
    assert!(integrity_is_intact(&db).await);
    assert!(db.search("bjorn", 10).await.unwrap().is_empty());
    assert!(db.search("flamsk", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn finds_a_title_with_a_capital_sharp_s() {
    let db = Database::open_in_memory().await.unwrap();
    let movies = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    place(&db, movies, "/m/strasse.mkv", movie("STRAẞE")).await;
    assert_eq!(db.search("strasse", 10).await.unwrap()[0].title, "STRAẞE");
    assert_eq!(db.search("STRAẞE", 10).await.unwrap()[0].title, "STRAẞE");
}

#[tokio::test]
async fn a_query_with_a_letter_finds_a_title_without_it() {
    let db = Database::open_in_memory().await.unwrap();
    let movies = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    place(&db, movies, "/m/plain.mkv", movie("Soren")).await;
    assert_eq!(db.search("Søren", 10).await.unwrap()[0].title, "Soren");
    assert_eq!(db.search("SÖREN", 10).await.unwrap()[0].title, "Soren");
}
