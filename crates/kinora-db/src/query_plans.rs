//! Query plans of the queries behind the grids, the counts and search.
//!
//! A page of 200 items must not make SQLite read every row of
//! `media_items`, and a single library's grid must read its page off an
//! index instead of sorting every matching row for each page.
//!
//! A filter that also has an index (a year range, say) makes SQLite choose
//! between filtering and ordering, so only the unfiltered grid is checked
//! for sorting; no index can do both. A view with several kinds, an "all
//! libraries" grid and the home rows merge several index ranges and sort
//! the result, and the last-played order comes from a joined table, so
//! those are checked for table scans only.

use sqlx::{Execute, QueryBuilder, Row, Sqlite};

use crate::{Database, ItemQuery, ItemSort};

/// A page of 200 of 5 100 items: a plan that reads every row is a real
/// cost. The plan SQLite picks does not depend on the number of rows.
const PAGE: i64 = 200;

/// The sorts a grid offers. Number comes from the server API.
const SORTS: [ItemSort; 6] = [
    ItemSort::Title,
    ItemSort::Added,
    ItemSort::Year,
    ItemSort::Rating,
    ItemSort::Number,
    ItemSort::LastPlayed,
];

/// The filter sets the library page sends, one at a time.
const FILTERS: [&str; 10] = [
    "none",
    "unwatched",
    "favorites",
    "genre",
    "person",
    "year",
    "height",
    "search",
    "ids",
    "parent",
];

/// Ids of the rows the filters name.
struct Context {
    item: i64,
    show: i64,
    person: i64,
}

/// Five thousand items over three libraries, with the genres, people,
/// watch state and files the filters read.
async fn filled() -> (tempfile::TempDir, Database, Vec<i64>, Context) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("library.db"))
        .await
        .unwrap();
    let movies = db
        .create_library("Movies", kinora_core::LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let tv = db
        .create_library("TV", kinora_core::LibraryKind::Tv)
        .await
        .unwrap()
        .id;
    let music = db
        .create_library("Music", kinora_core::LibraryKind::Music)
        .await
        .unwrap()
        .id;
    let show: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'show', 'Show', 'show', 0, 0) RETURNING id",
    )
    .bind(tv)
    .fetch_one(db.pool())
    .await
    .unwrap();
    for (library, kind, n, parent) in [
        (movies, "movie", 1_000, None),
        (movies, "video", 1_000, None),
        (tv, "season", 100, Some(show)),
        (tv, "episode", 1_000, Some(show)),
        (music, "artist", 500, None),
        (music, "album", 500, None),
        (music, "track", 1_000, None),
    ] {
        sqlx::query(
            "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < ?1)
             INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, year,
                                      added_at, updated_at, rating, season_number,
                                      episode_number, track_number, disc_number)
             SELECT ?2, ?3, ?4, 'Item ' || (x % 500), 'item ' || printf('%04d', x % 500),
                    1950 + x % 70, x, x, (x % 21) / 2.0, x % 5 + 1, x % 20 + 1,
                    x % 7 + 1, x % 3 + 1
             FROM n",
        )
        .bind(n)
        .bind(library)
        .bind(kind)
        .bind(parent)
        .execute(db.pool())
        .await
        .unwrap();
    }
    // Watch state for every fourth item, favourites for every seventh,
    // genres for every third, credits for every fifth and a file with a
    // resolution for every tenth.
    sqlx::query("INSERT INTO genres (name) VALUES ('Drama')")
        .execute(db.pool())
        .await
        .unwrap();
    for sql in [
        "INSERT INTO user_item_data (user_id, item_id, watched, favorite, last_played_at)
         SELECT 1, id, id % 2, id % 7 = 0, id FROM media_items WHERE id % 4 = 0",
        "INSERT INTO item_genres (item_id, genre_id)
         SELECT id, (SELECT id FROM genres) FROM media_items WHERE id % 3 = 0",
        "INSERT INTO media_files (id, library_id, path, size_bytes, modified_at, kind, height, added_at)
         SELECT id, library_id, '/m/' || id, 1, 1, 'video', 480 * (id % 4 + 1), 1
         FROM media_items WHERE id % 10 = 0",
        "INSERT INTO media_item_files (item_id, file_id)
         SELECT id, id FROM media_items WHERE id % 10 = 0",
    ] {
        sqlx::query(sql).execute(db.pool()).await.unwrap();
    }
    sqlx::query("INSERT INTO people (name) VALUES ('Someone')")
        .execute(db.pool())
        .await
        .unwrap();
    let person: i64 = sqlx::query_scalar("SELECT id FROM people")
        .fetch_one(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO credits (item_id, person_id, role, position)
         SELECT id, ?, 'actor', 0 FROM media_items WHERE id % 5 = 0",
    )
    .bind(person)
    .execute(db.pool())
    .await
    .unwrap();
    let item: i64 = sqlx::query_scalar(
        "SELECT id FROM media_items WHERE kind = 'movie' AND library_id = ? ORDER BY id LIMIT 1",
    )
    .bind(movies)
    .fetch_one(db.pool())
    .await
    .unwrap();
    (
        dir,
        db,
        vec![movies, tv, music],
        Context { item, show, person },
    )
}

/// The plan SQLite would use for `query`, from `EXPLAIN QUERY PLAN`.
async fn plan(db: &Database, mut builder: QueryBuilder<Sqlite>) -> Vec<String> {
    let mut query = builder.build();
    let args = query
        .take_arguments()
        .unwrap()
        .expect("every query binds its values");
    let sql = format!("EXPLAIN QUERY PLAN {}", query.sql().as_str());
    let rows = sqlx::query_with::<Sqlite, _>(sqlx::AssertSqlSafe(sql), args)
        .fetch_all(db.pool())
        .await
        .unwrap();
    rows.iter().map(|r| r.get::<String, _>("detail")).collect()
}

/// A scan without an index is caught, but an index scan, the full-text
/// scan, a subquery and a rowid lookup are not.
#[test]
fn a_full_scan_is_recognised() {
    let scan = ["SCAN i", "SCAN media_items"];
    for line in scan {
        assert!(
            reads_whole_item_table(&[line.to_string()]).is_some(),
            "{line:?}"
        );
    }
    let indexed = [
        "SEARCH i USING COVERING INDEX media_items_title_order (library_id=? AND kind=?)",
        "SCAN i USING COVERING INDEX media_items_added",
        "SCAN media_items_fts VIRTUAL TABLE INDEX 0:M3",
        "SCAN (subquery-2)",
        "SEARCH media_items USING INTEGER PRIMARY KEY (rowid=?)",
    ];
    for line in indexed {
        assert!(
            reads_whole_item_table(&[line.to_string()]).is_none(),
            "{line:?}"
        );
    }
}

/// `SCAN i` with no `USING`: SQLite reads the table's rows one by one.
fn reads_whole_item_table(plan: &[String]) -> Option<String> {
    plan.iter().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("SCAN ")?;
        let table = rest == "i"
            || rest == "media_items"
            || rest.starts_with("i ")
            || rest.starts_with("i(")
            || rest.starts_with("media_items ");
        (table && !rest.contains(" USING ")).then(|| line.to_string())
    })
}

fn assert_no_table_scan(what: &str, plan: &[String]) {
    if let Some(line) = reads_whole_item_table(plan) {
        panic!("{what} reads the whole items table ({line}): {plan:#?}");
    }
}

fn assert_no_sort(what: &str, plan: &[String]) {
    if plan.iter().any(|l| l.contains("USE TEMP B-TREE FOR")) {
        panic!("{what} sorts every matching row for the page: {plan:#?}");
    }
    assert!(
        plan.iter().any(|l| l.starts_with("SEARCH i ")),
        "{what} does not read a page off an index: {plan:#?}"
    );
}

fn filtered(q: &mut ItemQuery, filter: &str, ctx: &Context) {
    match filter {
        "none" => {}
        "unwatched" => q.unwatched_only = true,
        "favorites" => q.favorites_only = true,
        "genre" => q.genre = Some("Drama".into()),
        "person" => q.person_id = Some(ctx.person),
        "year" => {
            q.min_year = Some(1960);
            q.max_year = Some(2000);
        }
        "height" => q.min_height = Some(1_080),
        "search" => q.search = Some("item".into()),
        "ids" => q.ids = vec![ctx.item, ctx.item + 1],
        "parent" => q.parent_id = Some(ctx.show),
        other => unreachable!("{other}"),
    }
}

/// Every grid, count, home row and search query the app sends reads a
/// page off an index instead of reading every item of the table.
#[tokio::test]
async fn no_grid_query_scans_the_items_table() {
    let (_dir, db, libraries, ctx) = filled().await;
    let [movies, tv, music] = [libraries[0], libraries[1], libraries[2]];
    let mut cases: Vec<(String, ItemQuery)> = Vec::new();
    for (kind, library) in [
        ("movie", movies),
        ("video", movies),
        ("show", tv),
        ("episode", tv),
        ("album", music),
        ("artist", music),
        ("track", music),
    ] {
        for sort in SORTS {
            for descending in [false, true] {
                for filter in FILTERS {
                    let mut q = ItemQuery {
                        library_id: Some(library),
                        kinds: vec![kind.into()],
                        sort,
                        descending,
                        limit: Some(PAGE),
                        ..Default::default()
                    };
                    filtered(&mut q, filter, &ctx);
                    cases.push((format!("{kind} {sort:?} {descending} {filter}"), q));
                }
            }
        }
    }
    // The movies view lists two kinds, "All libraries" several libraries,
    // and the home rows no library at all.
    for sort in SORTS {
        let mut q = ItemQuery {
            library_id: Some(movies),
            kinds: vec!["movie".into(), "video".into()],
            sort,
            descending: true,
            limit: Some(PAGE),
            ..Default::default()
        };
        cases.push((format!("movie+video {sort:?}"), q.clone()));
        q.library_ids = vec![movies, tv];
        q.library_id = None;
        q.kinds = vec!["movie".into()];
        cases.push((format!("all libraries {sort:?}"), q.clone()));
        q.kinds = vec![
            "movie".into(),
            "episode".into(),
            "album".into(),
            "video".into(),
        ];
        cases.push((format!("home {sort:?}"), q));
    }
    for (label, q) in &cases {
        assert_no_table_scan(label, &plan(&db, db.page_ids_query(q)).await);
        assert_no_table_scan(
            &format!("count {label}"),
            &plan(&db, db.count_query(q)).await,
        );
    }
}

/// A single library's grid reads its page in order straight off an index,
/// for every sort but the last played (whose order comes from a joined
/// table, which no index of `media_items` can carry), in both directions.
#[tokio::test]
async fn a_single_library_grid_reads_its_page_off_an_index() {
    let (_dir, db, libraries, _ctx) = filled().await;
    for (kind, library) in [
        ("movie", libraries[0]),
        ("show", libraries[1]),
        ("episode", libraries[1]),
        ("album", libraries[2]),
        ("track", libraries[2]),
    ] {
        for sort in SORTS {
            if sort == ItemSort::LastPlayed {
                continue;
            }
            for descending in [false, true] {
                let q = ItemQuery {
                    library_id: Some(library),
                    kinds: vec![kind.into()],
                    sort,
                    descending,
                    limit: Some(PAGE),
                    offset: Some(PAGE * 3),
                    ..Default::default()
                };
                let label = format!("{kind} {sort:?} {descending}");
                assert_no_sort(&label, &plan(&db, db.page_ids_query(&q)).await);
            }
        }
    }
}

/// A page that continues after the item the one before it ended at reads
/// its page off an index too, in both directions, for every sort but the
/// last played: the cursor is a row value compared against the same
/// expressions the order indexes are built over.
#[tokio::test]
async fn a_page_after_a_key_reads_off_an_index() {
    let (_dir, db, libraries, ctx) = filled().await;
    for (kind, library) in [
        ("movie", libraries[0]),
        ("video", libraries[0]),
        ("show", libraries[1]),
        ("episode", libraries[1]),
        ("album", libraries[2]),
        ("track", libraries[2]),
    ] {
        for sort in SORTS {
            if sort == ItemSort::LastPlayed {
                continue;
            }
            for descending in [false, true] {
                let q = ItemQuery {
                    library_id: Some(library),
                    kinds: vec![kind.into()],
                    sort,
                    descending,
                    limit: Some(PAGE),
                    ..Default::default()
                };
                let cursor = db
                    .page_cursor(&q, ctx.item)
                    .await
                    .unwrap()
                    .expect("the item exists");
                let label = format!("{kind} {sort:?} {descending} after a key");
                assert_no_sort(
                    &label,
                    &plan(&db, db.page_ids_query_after(&q, Some(&cursor))).await,
                );
            }
        }
    }
}

/// Search reads its matches from the full-text index and the items by id.
#[tokio::test]
async fn a_search_does_not_scan_the_items_table() {
    let (_dir, db, _, _) = filled().await;
    let kinds: Vec<String> = [
        "movie", "video", "show", "episode", "artist", "album", "track",
    ]
    .iter()
    .map(|k| (*k).to_string())
    .collect();
    for (text, per_kind) in [("item", 24), ("film", 1), ("item 0042", 200)] {
        let Some(fts) = crate::browse::fts_query(text) else {
            continue;
        };
        let items = plan(&db, db.search_ids_query(&fts, &kinds, per_kind, 0)).await;
        assert_no_table_scan(text, &items);
        let counts = plan(&db, db.search_counts_query(&fts, &kinds)).await;
        assert_no_table_scan(text, &counts);
    }
}
