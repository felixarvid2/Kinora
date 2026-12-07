//! `EXPLAIN QUERY PLAN` for the queries behind the library grids.
//!
//! A grid asks for one page of 200 items and a count; both have to answer
//! from an index rather than sorting or scanning every item. These tests run
//! the real query builders (so they check the SQL `list_items`,
//! `count_items` and `search` run) against a database with a few thousand
//! items and fail when a plan reads the whole `media_items` table with no
//! index (`SCAN` without `USING`) or sorts a page in a temporary B-tree.

use sqlx::{QueryBuilder, Sqlite};

use crate::browse::{push_count_query, push_page_ids};
use crate::search::search_sql;
use crate::{Database, ItemQuery, ItemSort};

const KINDS: [&str; 7] = [
    "movie", "video", "show", "episode", "album", "artist", "track",
];

/// Every plan line for a query, from every connection of the pool, because
/// `EXPLAIN QUERY PLAN` may be answered by a different one each time.
async fn plan(db: &Database, sql: &str) -> Vec<String> {
    let rows: Vec<(i64, i64, i64, String)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
            .fetch_all(db.pool())
            .await
            .unwrap();
    rows.into_iter().map(|(_, _, _, detail)| detail).collect()
}

/// A page's ids are chosen from the bare table, exactly as `list_items`
/// does, with no user data (the local user has none in this fixture).
fn page_sql(q: &ItemQuery) -> String {
    let mut b: QueryBuilder<Sqlite> = QueryBuilder::new("");
    push_page_ids(&mut b, q, crate::LOCAL_USER_ID);
    b.sql().as_str().to_owned()
}

fn count_sql(q: &ItemQuery) -> String {
    let mut b: QueryBuilder<Sqlite> = QueryBuilder::new("");
    push_count_query(&mut b, q, crate::LOCAL_USER_ID);
    b.sql().as_str().to_owned()
}

/// A scan of the item table itself, which a grid must never need. The
/// full-text index (`media_items_fts`) is scanned on purpose: it is the
/// search index, not the table.
fn scans_the_item_table(detail: &str) -> bool {
    let table = detail.strip_prefix("SCAN ").map(|rest| rest.trim_end());
    let Some(rest) = table else { return false };
    let name = rest.split(' ').next().unwrap_or(rest);
    matches!(name, "i" | "media_items")
}

/// Five libraries, 5 100 items over every kind, with genres, a person,
/// watch state and files (with heights) so every filter can match.
async fn fixture() -> Database {
    let db = Database::open_in_memory().await.unwrap();
    let mut libs = Vec::new();
    for name in ["A", "B", "C", "D", "E"] {
        libs.push(
            db.create_library(name, kinora_core::LibraryKind::Movies)
                .await
                .unwrap()
                .id,
        );
    }
    // 5 100 items: a repeating title, year and rating (so ties are broken),
    // one of the seven kinds each, spread over the five libraries.
    sqlx::query(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 5100)
         INSERT INTO media_items (library_id, kind, title, sort_title, year, rating, added_at,
                                  updated_at, season_number, episode_number, track_number, disc_number)
         SELECT ?1 + (x % 5),
                CASE x % 7 WHEN 0 THEN 'movie' WHEN 1 THEN 'video' WHEN 2 THEN 'show'
                           WHEN 3 THEN 'episode' WHEN 4 THEN 'album' WHEN 5 THEN 'artist'
                           ELSE 'track' END,
                'Film ' || (x % 300), 'film ' || printf('%04d', x % 300),
                1950 + (x % 70), (x % 100) / 10.0, x, x,
                x % 20, x % 100, x % 50, 1 + (x % 3)
         FROM n",
    )
    .bind(libs[0])
    .execute(db.pool())
    .await
    .unwrap();
    // Every item in one genre, a fifth of them credited to one person.
    sqlx::query("INSERT INTO genres (name) VALUES ('Drama')")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO item_genres (item_id, genre_id) SELECT id, 1 FROM media_items")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO people (name) VALUES ('Someone')")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO credits (item_id, person_id, role, position)
         SELECT id, 1, 'actor', 0 FROM media_items WHERE id % 5 = 0",
    )
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_files (library_id, path, size_bytes, modified_at, kind, height, added_at)
         SELECT ?1, '/m/' || id || '.mkv', 1000, 0, 'video', 480 + (id % 5) * 360, 0
         FROM media_items",
    )
    .bind(libs[0])
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::query("INSERT INTO media_item_files (item_id, file_id) SELECT id, id FROM media_items")
        .execute(db.pool())
        .await
        .unwrap();
    // Some watch state, so the unwatched and favourites filters match some.
    sqlx::query(
        "INSERT INTO user_item_data (user_id, item_id, watched, favorite, last_played_at)
         SELECT 1, id, id % 2, id % 3 = 0, id FROM media_items WHERE id % 4 = 0",
    )
    .execute(db.pool())
    .await
    .unwrap();
    db
}

/// A grid of one library and one kind: what a library page asks for.
fn grid(library_id: i64, kind: &str) -> ItemQuery {
    ItemQuery {
        library_id: Some(library_id),
        kinds: vec![kind.to_string()],
        limit: Some(200),
        ..Default::default()
    }
}

#[tokio::test]
async fn no_grid_query_scans_the_items_table() {
    let db = fixture().await;
    let lib = db.list_libraries().await.unwrap()[0].id;
    let sorts = [
        ItemSort::Title,
        ItemSort::Added,
        ItemSort::Year,
        ItemSort::Rating,
        ItemSort::Number,
        ItemSort::LastPlayed,
    ];
    type Filter = (&'static str, Box<dyn Fn(&mut ItemQuery)>);
    let filters: Vec<Filter> = vec![
        ("none", Box::new(|_| {})),
        ("unwatched", Box::new(|q| q.unwatched_only = true)),
        ("favourites", Box::new(|q| q.favorites_only = true)),
        ("genre", Box::new(|q| q.genre = Some("Drama".into()))),
        ("person", Box::new(|q| q.person_id = Some(1))),
        (
            "years",
            Box::new(|q| {
                q.min_year = Some(1980);
                q.max_year = Some(2020);
            }),
        ),
        ("height", Box::new(|q| q.min_height = Some(720))),
        ("search", Box::new(|q| q.search = Some("film 12".into()))),
        ("ids", Box::new(|q| q.ids = (1..=50).collect())),
        ("parent", Box::new(|q| q.parent_id = Some(7))),
    ];
    for kind in KINDS {
        for sort in sorts {
            for descending in [false, true] {
                for (name, filter) in &filters {
                    let mut q = grid(lib, kind);
                    q.sort = sort;
                    q.descending = descending;
                    filter(&mut q);
                    let what = format!("{kind} {sort:?} {descending} {name}");
                    for detail in plan(&db, &page_sql(&q)).await {
                        assert!(
                            !scans_the_item_table(&detail),
                            "list_items ({what}) scans the item table: {detail}"
                        );
                    }
                    for detail in plan(&db, &count_sql(&q)).await {
                        assert!(
                            !scans_the_item_table(&detail),
                            "count_items ({what}) scans the item table: {detail}"
                        );
                    }
                }
            }
        }
    }

    // "All libraries" (library_ids, no library_id) and the home rows.
    let mut all = ItemQuery {
        library_ids: vec![lib, lib + 1],
        kinds: vec!["movie".into()],
        limit: Some(200),
        ..Default::default()
    };
    for sort in sorts {
        for descending in [false, true] {
            all.sort = sort;
            all.descending = descending;
            for detail in plan(&db, &page_sql(&all)).await {
                assert!(
                    !scans_the_item_table(&detail),
                    "all libraries {sort:?} {descending}: {detail}"
                );
            }
        }
    }
    let rows = [
        ItemQuery {
            kinds: vec!["movie".into()],
            sort: ItemSort::Added,
            descending: true,
            limit: Some(20),
            ..Default::default()
        },
        ItemQuery {
            kinds: vec!["movie", "episode", "video", "track"]
                .into_iter()
                .map(String::from)
                .collect(),
            sort: ItemSort::LastPlayed,
            descending: true,
            limit: Some(60),
            ..Default::default()
        },
        ItemQuery {
            kinds: vec!["movie", "show", "album", "artist", "video"]
                .into_iter()
                .map(String::from)
                .collect(),
            sort: ItemSort::Title,
            favorites_only: true,
            limit: Some(20),
            ..Default::default()
        },
    ];
    for q in &rows {
        for detail in plan(&db, &page_sql(q)).await {
            assert!(!scans_the_item_table(&detail), "home row: {detail}");
        }
    }
}

/// Reading a page in order from the start of an index, or backwards from its
/// end, is what lets one index serve both directions. A temporary B-tree
/// would sort every matching row for each page, which is the cost this task
/// removed.
#[tokio::test]
async fn a_single_library_grid_reads_its_page_off_an_index() {
    let db = fixture().await;
    let lib = db.list_libraries().await.unwrap()[0].id;
    for kind in KINDS {
        for sort in [
            ItemSort::Title,
            ItemSort::Added,
            ItemSort::Year,
            ItemSort::Rating,
            ItemSort::Number,
        ] {
            for descending in [false, true] {
                // A deep page, as a user scrolling far down the grid asks for.
                let mut q = grid(lib, kind);
                q.sort = sort;
                q.descending = descending;
                q.offset = Some(400);
                let lines = plan(&db, &page_sql(&q)).await;
                let what = format!("{kind} {sort:?} {descending}");
                assert!(
                    lines.iter().any(|l| l.contains("SEARCH i USING")),
                    "{what}: no index read: {lines:?}"
                );
                assert!(
                    !lines.iter().any(|l| l.contains("TEMP B-TREE")),
                    "{what}: sorts the page: {lines:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn search_reads_the_item_table_by_key() {
    let db = fixture().await;
    let sql = search_sql();
    let lines = plan(&db, &sql).await;
    assert!(
        lines
            .iter()
            .any(|l| l.contains("SEARCH i USING") || l.contains("SEARCH media_items USING")),
        "search should read media_items by key: {lines:?}"
    );
    for detail in &lines {
        assert!(!scans_the_item_table(detail), "search: {detail}");
    }
}
