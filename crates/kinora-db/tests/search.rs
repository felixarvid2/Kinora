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

/// A title and every way a user may type it: as it is, in another case, and
/// without its accents. The FTS5 tokenizer folds these itself.
const ACCENTED: &[(&str, &[&str])] = &[
    ("Amélie", &["Amélie", "amelie", "AMÉLIE"]),
    ("Ålder", &["Ålder", "alder", "ÅLDER"]),
    ("Ängel", &["Ängel", "angel"]),
    ("Öland", &["Öland", "oland"]),
    ("Smörgåsbord", &["Smörgåsbord", "smorgasbord"]),
    ("Dvořák", &["Dvořák", "dvorak"]),
    ("Ça", &["Ça", "ca"]),
    ("Ñandú", &["Ñandú", "nandu"]),
    ("Škoda", &["Škoda", "skoda"]),
    ("Žižek", &["Žižek", "zizek"]),
];

/// Titles with letters the tokenizer keeps, one row per replacement:
/// `æ`, `Æ`, `œ`, `Œ`, `ø`, `Ø`, `ß`, `ẞ`, `þ`, `Þ`, `ð`, `Ð`, `đ`, `Đ`,
/// `ł`, `Ł`, `ħ`, `Ħ` and `ı`, each with what search finds it by.
const KEPT: &[(&str, &str)] = &[
    ("Sæter", "saeter"),
    ("Ærø", "aero"),
    ("cœur", "coeur"),
    ("Œuvre", "oeuvre"),
    ("Søren", "soren"),
    ("Ørsted", "orsted"),
    ("Straße", "strasse"),
    ("STRAẞE", "strasse"),
    ("þing", "thing"),
    ("Þór", "thor"),
    ("ðing", "ding"),
    ("Ðor", "dor"),
    ("Đorđe", "dorde"),
    ("Żółw", "zolw"),
    ("Łódź", "lodz"),
    ("ħabel", "habel"),
    ("Ħal Saflieni", "hal saflieni"),
    ("Kılıç", "kilic"),
];

#[tokio::test]
async fn finds_titles_without_their_accents_or_case() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    for (i, (title, _)) in ACCENTED.iter().enumerate() {
        place(&db, lib, &format!("/m/{i}.mkv"), movie(title)).await;
    }
    for (title, queries) in ACCENTED {
        for q in *queries {
            let found = db.search(q, 10).await.unwrap();
            let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
            assert!(
                titles.contains(title),
                "{q:?} does not find {title:?}: {titles:?}"
            );
        }
    }
}

#[tokio::test]
async fn finds_titles_with_letters_the_tokenizer_keeps() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    for (i, (title, _)) in KEPT.iter().enumerate() {
        place(&db, lib, &format!("/m/{i}.mkv"), movie(title)).await;
    }
    // Both the folded text and the title as it is are folded before the query.
    for (title, q) in KEPT {
        for wanted in [*q, *title] {
            let found = db.search(wanted, 10).await.unwrap();
            let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
            assert!(
                titles.contains(title),
                "{wanted:?} does not find {title:?}: {titles:?}"
            );
        }
    }
}

#[tokio::test]
async fn folds_original_titles_and_overviews_too() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let id = place(&db, lib, "/m/quiet.mkv", movie("Quiet Days")).await;
    db.edit_item(
        id,
        &kinora_db::ItemEdit {
            original_title: Some("Straße der Gewalt".into()),
            overview: Some("Søren walks through Ærø.".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    for q in ["strasse", "soren", "aero"] {
        let found = db.search(q, 10).await.unwrap();
        assert!(
            found.iter().any(|i| i.id == id),
            "{q:?} does not find the item"
        );
    }
    assert!(db.search("tor", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_title_edit_folds_the_new_title() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let id = place(&db, lib, "/m/quiet.mkv", movie("Quiet Days")).await;
    db.edit_item(
        id,
        &kinora_db::ItemEdit {
            title: Some("Ørsted".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    assert!(
        db.search("orsted", 10)
            .await
            .unwrap()
            .iter()
            .any(|i| i.id == id)
    );
    assert!(
        db.search("quiet", 10).await.unwrap().is_empty(),
        "the old title is no longer indexed"
    );
}

#[tokio::test]
async fn a_library_grid_search_folds_the_text() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    place(&db, lib, "/m/aero.mkv", movie("Ærø")).await;
    place(&db, lib, "/m/quiet.mkv", movie("Quiet Days")).await;

    let page = db
        .list_items(&kinora_db::ItemQuery {
            library_ids: vec![lib],
            search: Some("aero".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    let titles: Vec<&str> = page.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, ["Ærø"]);
}

/// A library that already holds items gets them folded when the newest
/// migration rebuilds the index, without rewriting the items themselves.
#[tokio::test]
async fn an_existing_library_is_folded_on_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.path().join("library.db"))
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");

    // The library as the version before the folded columns left it.
    let old = dir.path().join("old");
    std::fs::create_dir(&old).unwrap();
    for entry in std::fs::read_dir(&migrations).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().as_ref() < "0014" {
            std::fs::copy(entry.path(), old.join(entry.file_name())).unwrap();
        }
    }
    sqlx::migrate::Migrator::new(old.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO libraries (id, name, kind, position, created_at, updated_at) VALUES (1, 'Films', 'movies', 0, 0, 0)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO media_items (library_id, kind, title, original_title, overview, sort_title, added_at, updated_at)
         VALUES (1, 'movie', 'Ærø', 'Straße', 'Søren walks', 'aero', 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Only the newest migration, as an upgrade of the database above.
    let new = dir.path().join("new");
    std::fs::create_dir(&new).unwrap();
    let name = "0014_search_folds.sql";
    std::fs::copy(migrations.join(name), new.join(name)).unwrap();
    let mut migrator = sqlx::migrate::Migrator::new(new.as_path()).await.unwrap();
    migrator.set_ignore_missing(true);
    migrator.run(&pool).await.unwrap();

    for (q, wanted) in [("aero", 1), ("strasse", 1), ("soren", 1)] {
        let hits: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM media_items_fts WHERE media_items_fts MATCH ?",
        )
        .bind(q)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(hits, wanted, "{q:?}");
    }
    let title: String = sqlx::query_scalar("SELECT title FROM media_items WHERE id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(title, "Ærø", "the item itself is not rewritten");
}
