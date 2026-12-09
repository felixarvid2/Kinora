//! A library of 50 000 films: pages of the grid come back quickly and,
//! put together, list every film exactly once.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use kinora_core::LibraryKind;
use kinora_db::{Database, ItemQuery, ItemSort};

const FILMS: i64 = 50_000;

/// How much slower the last page of a grid may be than the first. The
/// summary of a page (posters, counts, progress) costs the same wherever
/// the page is, and a cursor finds its first row off the index, so only
/// that lookup grows with the depth: in a debug build here the last page
/// took about as long as the first for every sort (206–255 ms for 5 000
/// films per page), where `OFFSET` took 46 ms against 2 ms (TD-19).
const SLOWER: u32 = 5;

#[tokio::test]
async fn fifty_thousand_films_page_quickly_and_completely() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("library.db"))
        .await
        .unwrap();
    let a = db
        .create_library("A", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let b = db
        .create_library("B", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let other = db
        .create_library("Anime", LibraryKind::Anime)
        .await
        .unwrap()
        .id;
    // Titles repeat (every 1000th film shares a title) so ties are broken.
    sqlx::query(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < ?1)
         INSERT INTO media_items (library_id, kind, title, sort_title, year, added_at, updated_at)
         SELECT CASE WHEN x % 2 = 0 THEN ?2 ELSE ?3 END, 'movie',
                'Film ' || (x % 1000), 'film ' || printf('%04d', x % 1000), 1950 + x % 70, x, x
         FROM n",
    )
    .bind(FILMS)
    .bind(a)
    .bind(b)
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?1, 'movie', 'Elsewhere', 'elsewhere', 1, 1)",
    )
    .bind(other)
    .execute(db.pool())
    .await
    .unwrap();

    let query = ItemQuery {
        kinds: vec!["movie".into()],
        library_ids: vec![a, b],
        sort: ItemSort::Title,
        ..Default::default()
    };
    assert_eq!(db.count_items(&query).await.unwrap(), FILMS);

    let timed = |q: ItemQuery| {
        let db = db.clone();
        async move {
            let started = Instant::now();
            let page = db.list_items(&q).await.unwrap();
            (page, started.elapsed())
        }
    };
    let (first, first_took) = timed(ItemQuery {
        limit: Some(200),
        ..query.clone()
    })
    .await;
    let (deep, deep_took) = timed(ItemQuery {
        limit: Some(200),
        offset: Some(FILMS - 200),
        ..query.clone()
    })
    .await;
    let started = Instant::now();
    let count = db.count_items(&query).await.unwrap();
    let count_took = started.elapsed();
    // One library's grid, the usual case, reads its pages off an index.
    let (one, one_took) = timed(ItemQuery {
        library_ids: vec![a],
        limit: Some(200),
        offset: Some(FILMS / 2 - 200),
        ..query.clone()
    })
    .await;
    println!(
        "first page {first_took:?}, last page {deep_took:?}, count {count_took:?}, \
         last page of one library {one_took:?}"
    );
    assert_eq!((first.len(), deep.len(), count), (200, 200, FILMS));
    assert_eq!(one.len(), 200);
    assert!(one.iter().all(|i| i.library_id == a));
    // Generous bounds for an unoptimised test build on a slow machine.
    for took in [first_took, deep_took, count_took, one_took] {
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    // Every film once, across pages, also for a sort with many ties.
    for sort in [ItemSort::Title, ItemSort::Year] {
        let mut seen = HashSet::new();
        let mut offset = 0;
        loop {
            let page = db
                .list_items(&ItemQuery {
                    sort,
                    limit: Some(5000),
                    offset: Some(offset),
                    ..query.clone()
                })
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            offset += page.len() as i64;
            for item in page {
                assert!(seen.insert(item.id), "{sort:?}: {} listed twice", item.id);
            }
        }
        assert_eq!(seen.len() as i64, FILMS, "{sort:?}");
    }

    // A page that continues after the last item of the one before it
    // lists every film once too, for every sort, and its last page is not
    // slower than its first by more than `SLOWER`: the page itself costs
    // the same wherever it is, and the cursor finds where it starts.
    for sort in [
        ItemSort::Title,
        ItemSort::Year,
        ItemSort::Added,
        ItemSort::Rating,
        ItemSort::Number,
        ItemSort::LastPlayed,
    ] {
        let mut seen = HashSet::new();
        let mut after = None;
        let mut pages = Vec::new();
        loop {
            let started = Instant::now();
            let page = db
                .list_items(&ItemQuery {
                    sort,
                    limit: Some(5000),
                    offset: None,
                    after_id: after,
                    ..query.clone()
                })
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            pages.push(started.elapsed());
            let end = page.last().expect("the page is not empty");
            after = Some(end.id);
            for item in page {
                assert!(seen.insert(item.id), "{sort:?}: {} listed twice", item.id);
            }
        }
        // Pages of 5000, so 50 000 films come in ten.
        assert_eq!(pages.len() as i64, FILMS / 5000, "{sort:?}");
        assert_eq!(seen.len() as i64, FILMS, "{sort:?}");
        let first = *pages.first().expect("a page");
        let last = *pages.last().expect("a page");
        println!("{sort:?}: first page {first:?}, last page {last:?}");
        assert!(
            last <= first * SLOWER,
            "{sort:?}: the last page took {last:?}, more than {SLOWER} times the first ({first:?})"
        );
    }
}
