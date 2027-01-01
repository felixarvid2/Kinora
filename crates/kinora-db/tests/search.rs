//! Search across libraries.

use kinora_core::LibraryKind;
use kinora_db::{
    Database, FileRecord, ItemEdit, ItemPlacement, ItemSummary, SearchCount, SearchQuery,
    SearchResults,
};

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

/// The first page of a text search, with its counts.
async fn search(db: &Database, text: &str, limit: i64) -> SearchResults {
    db.search(&SearchQuery {
        text: text.into(),
        limit: Some(limit),
        ..Default::default()
    })
    .await
    .unwrap()
}

/// The items of the first page of a text search.
async fn shown(db: &Database, text: &str, limit: i64) -> Vec<ItemSummary> {
    search(db, text, limit).await.items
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

    let mut discovery = kinora_db::ItemQuery {
        kinds: vec!["episode".into()],
        search: Some("Harbour Watch".into()),
        ..Default::default()
    };
    assert!(db.list_items(&discovery).await.unwrap().is_empty());
    discovery.include_series = true;
    let episodes = db.list_items(&discovery).await.unwrap();
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].title, "Pilot");
    discovery.library_id = Some(movies);
    assert!(db.list_items(&discovery).await.unwrap().is_empty());

    let found = shown(&db, "harb", 10).await;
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
        shown(&db, "harbour", 1)
            .await
            .iter()
            .filter(|i| i.kind == "movie")
            .count(),
        1,
        "per-kind limit"
    );
    assert!(shown(&db, "  ", 10).await.is_empty());
    assert!(
        shown(&db, "\"; DROP", 10).await.is_empty(),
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
            let found = shown(&db, query, 10).await;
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
        assert_eq!(shown(&db, query, 10).await[0].title, "Søren");
    }
    assert_eq!(shown(&db, "kierkegaard", 10).await[0].title, "Søren");
    assert_eq!(shown(&db, "flamsk", 10).await[0].title, "Søren");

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
    assert!(shown(&db, "soren", 10).await.is_empty());
    assert_eq!(shown(&db, "bjorn", 10).await[0].id, id);
    assert_eq!(shown(&db, "flamsk", 10).await[0].id, id);

    sqlx::query("DELETE FROM media_items WHERE id = ?")
        .bind(id)
        .execute(db.pool())
        .await
        .unwrap();
    assert!(integrity_is_intact(&db).await);
    assert!(shown(&db, "bjorn", 10).await.is_empty());
    assert!(shown(&db, "flamsk", 10).await.is_empty());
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
    assert_eq!(shown(&db, "strasse", 10).await[0].title, "STRAẞE");
    assert_eq!(shown(&db, "STRAẞE", 10).await[0].title, "STRAẞE");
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
    assert_eq!(shown(&db, "Søren", 10).await[0].title, "Soren");
    assert_eq!(shown(&db, "SÖREN", 10).await[0].title, "Soren");
}

#[tokio::test]
async fn pages_each_kind_and_counts_every_match() {
    let db = Database::open_in_memory().await.unwrap();
    let movies = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let tv = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    for n in 0..30 {
        place(
            &db,
            movies,
            &format!("/m/northern-{n}.mkv"),
            movie(&format!("Northern Film {n:02}")),
        )
        .await;
    }
    place(&db, movies, "/m/southern.mkv", movie("Southern Film")).await;
    for n in 1..=3 {
        place(
            &db,
            tv,
            &format!("/t/northern-{n}.mkv"),
            ItemPlacement::Episode {
                show: "Northern Archive".into(),
                show_year: None,
                season: 1,
                episode: n,
                episode_end: None,
                title: Some(format!("Northern Log {n}")),
            },
        )
        .await;
    }

    // One page holds up to `limit` of each kind, and every page counts
    // the whole match, not what the page holds.
    let first = search(&db, "northern", 10).await;
    assert_eq!(first.items.len(), 10 + 1 + 3);
    assert_eq!(
        first.counts,
        [
            SearchCount {
                kind: "episode".into(),
                total: 3
            },
            SearchCount {
                kind: "movie".into(),
                total: 30
            },
            SearchCount {
                kind: "show".into(),
                total: 1
            },
        ]
    );

    // Walking the pages of one kind lists each match exactly once.
    for (kind, total) in [("movie", 30), ("show", 1), ("episode", 3)] {
        let mut ids = Vec::new();
        let mut offset = 0;
        loop {
            let page = db
                .search(&SearchQuery {
                    text: "northern".into(),
                    kinds: vec![kind.into()],
                    limit: Some(7),
                    offset: Some(offset),
                })
                .await
                .unwrap();
            assert_eq!(
                page.counts,
                [SearchCount {
                    kind: kind.into(),
                    total
                }],
                "{kind} counts its whole match on every page"
            );
            assert!(page.items.len() <= 7, "{kind} page is not larger than 7");
            if page.items.is_empty() {
                break;
            }
            ids.extend(page.items.iter().map(|i| i.id));
            assert!(ids.len() <= total as usize, "{kind} is listed past its end");
            offset += 7;
        }
        ids.sort_unstable();
        let mut unique = ids.clone();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "{kind} pages repeat an item");
        assert_eq!(ids.len(), total as usize, "{kind} is listed exactly once");
    }

    // A page past the last match is empty; the counts are unchanged.
    let beyond = db
        .search(&SearchQuery {
            text: "northern".into(),
            kinds: vec!["movie".into()],
            limit: Some(7),
            offset: Some(10_000),
        })
        .await
        .unwrap();
    assert!(beyond.items.is_empty());
    assert_eq!(
        beyond.counts,
        [SearchCount {
            kind: "movie".into(),
            total: 30
        }]
    );

    // A kind without a name is not searched, and a text that is only
    // punctuation matches nothing.
    let seasons = db
        .search(&SearchQuery {
            text: "northern".into(),
            kinds: vec!["season".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(seasons.items.is_empty());
    assert!(seasons.counts.is_empty());
    let punctuation = db
        .search(&SearchQuery {
            text: "  \" ; ".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(punctuation.items.is_empty());
    assert!(punctuation.counts.is_empty());
}
