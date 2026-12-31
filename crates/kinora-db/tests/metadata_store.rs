//! Applying provider metadata: locked fields, aliases, credits, the cache.

use kinora_core::LibraryKind;
use kinora_db::{
    CreditInput, Database, FileRecord, ItemEdit, ItemMetadata, ItemPlacement, ItemQuery,
};

async fn file(db: &Database, lib: i64, folder: i64, path: &str) -> i64 {
    db.upsert_file(&FileRecord {
        library_id: lib,
        folder_id: Some(folder),
        path: path.into(),
        size_bytes: 1,
        modified_at: 1,
        kind: "video".into(),
        ..Default::default()
    })
    .await
    .unwrap()
}

fn episode(show: &str, season: i32, episode: i32) -> ItemPlacement {
    ItemPlacement::Episode {
        show: show.into(),
        show_year: None,
        season,
        episode,
        episode_end: None,
        title: None,
    }
}

#[tokio::test]
async fn episode_dates_match_in_list_and_detail_without_an_extra_level() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let f = file(&db, lib, folder, "/tv/north.s01e02.mkv").await;
    let id = db
        .place_file(lib, f, &episode("North", 1, 2))
        .await
        .unwrap();
    assert!(db.item_summary(id).await.unwrap().release_date.is_none());
    db.apply_metadata(
        id,
        &ItemMetadata {
            release_date: Some("2026-03-29".into()),
            ..Default::default()
        },
        true,
    )
    .await
    .unwrap();
    let episodes = db
        .list_items(&ItemQuery {
            kinds: vec!["episode".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    let list = serde_json::to_value(&episodes[0]).unwrap();
    let detail = serde_json::to_value(db.item_detail(id).await.unwrap()).unwrap();
    assert_eq!(list["releaseDate"], "2026-03-29");
    assert_eq!(detail["releaseDate"], list["releaseDate"]);
}

#[tokio::test]
async fn renamed_show_keeps_collecting_episodes() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let f1 = file(&db, lib, folder, "/tv/the.office.us.s01e01.mkv").await;
    let ep1 = db
        .place_file(lib, f1, &episode("The Office US", 1, 1))
        .await
        .unwrap();
    let show = db.item_detail(ep1).await.unwrap().ancestors[0].id;

    // A provider knows the show under another name.
    let meta = ItemMetadata {
        title: Some("The Office".into()),
        year: Some(2005),
        ..Default::default()
    };
    db.apply_metadata(show, &meta, true).await.unwrap();

    // The next episode, still named the old way, lands in the same show.
    let f2 = file(&db, lib, folder, "/tv/the.office.us.s01e02.mkv").await;
    let ep2 = db
        .place_file(lib, f2, &episode("The Office US", 1, 2))
        .await
        .unwrap();
    assert_eq!(db.item_detail(ep2).await.unwrap().ancestors[0].id, show);
    let shows = db
        .list_items(&ItemQuery {
            kinds: vec!["show".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(shows.len(), 1);
    assert_eq!(shows[0].title, "The Office");
    assert_eq!(db.item_detail(show).await.unwrap().match_status, "matched");
}

#[tokio::test]
async fn movie_renamed_by_the_user_still_matches_its_files() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let f1 = file(&db, lib, folder, "/m/Heat.1995.720p.mkv").await;
    let placement = ItemPlacement::Movie {
        title: "Heat".into(),
        year: Some(1995),
    };
    let movie = db.place_file(lib, f1, &placement).await.unwrap();
    db.edit_item(
        movie,
        &ItemEdit {
            title: Some("Heat (Director's Definitive Edition)".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // A second version of the same file name pattern joins the edited movie.
    let f2 = file(&db, lib, folder, "/m/Heat.1995.2160p.mkv").await;
    assert_eq!(db.place_file(lib, f2, &placement).await.unwrap(), movie);
}

#[tokio::test]
async fn locked_fields_survive_metadata() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let f = file(&db, lib, folder, "/m/Arrival.2016.mkv").await;
    let movie = db
        .place_file(
            lib,
            f,
            &ItemPlacement::Movie {
                title: "Arrival".into(),
                year: Some(2016),
            },
        )
        .await
        .unwrap();
    db.edit_item(
        movie,
        &ItemEdit {
            overview: Some("My own summary".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let meta = ItemMetadata {
        title: Some("Arrival".into()),
        overview: Some("A linguist works with the military…".into()),
        tagline: Some("Why are they here?".into()),
        rating: Some(7.6),
        genres: Some(vec!["Drama".into(), "Science Fiction".into()]),
        credits: vec![
            CreditInput {
                name: "Amy Adams".into(),
                role: "actor".into(),
                character: Some("Louise Banks".into()),
                provider: Some("tmdb".into()),
                external_id: Some("9273".into()),
            },
            CreditInput {
                name: "Denis Villeneuve".into(),
                role: "director".into(),
                character: None,
                provider: Some("tmdb".into()),
                external_id: Some("137427".into()),
            },
        ],
        external_ids: vec![
            ("tmdb".into(), "329865".into()),
            ("imdb".into(), "tt2543164".into()),
        ],
        ..Default::default()
    };
    db.apply_metadata(movie, &meta, true).await.unwrap();
    // Applying twice must not duplicate people or credits.
    db.apply_metadata(movie, &meta, true).await.unwrap();

    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(
        d.summary.overview.as_deref(),
        Some("My own summary"),
        "locked field was overwritten"
    );
    assert_eq!(d.tagline.as_deref(), Some("Why are they here?"));
    assert_eq!(d.summary.rating, Some(7.6));
    assert_eq!(d.genres, ["Drama", "Science Fiction"]);
    assert_eq!(d.credits.len(), 2);
    // Directors are listed before cast.
    assert_eq!(d.credits[0].name, "Denis Villeneuve");
    assert_eq!(d.credits[1].character.as_deref(), Some("Louise Banks"));
    assert_eq!(d.external_ids.len(), 2);
    // A manual edit makes the item "manual"; metadata does not demote it.
    assert_eq!(d.match_status, "manual");
    assert_eq!(
        db.external_id(movie, "tmdb").await.unwrap().as_deref(),
        Some("329865")
    );

    db.clear_match(movie).await.unwrap();
    assert!(db.external_id(movie, "tmdb").await.unwrap().is_none());
}

#[tokio::test]
async fn match_targets_and_attempts() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let f = file(&db, lib, folder, "/m/Arrival.2016.mkv").await;
    let movie = db
        .place_file(
            lib,
            f,
            &ItemPlacement::Movie {
                title: "Arrival".into(),
                year: Some(2016),
            },
        )
        .await
        .unwrap();
    assert_eq!(db.match_targets(lib, false).await.unwrap().len(), 1);
    db.mark_match_attempt(movie, "failed").await.unwrap();
    assert!(
        db.match_targets(lib, false).await.unwrap().is_empty(),
        "failed items are not retried automatically"
    );
    assert_eq!(
        db.match_targets(lib, true).await.unwrap().len(),
        1,
        "a manual refresh retries"
    );
    // An answer that cannot be read leaves it unmatched, not failed: the next
    // automatic run tries it again.
    db.mark_unreadable_answer(movie).await.unwrap();
    assert_eq!(
        db.item_detail(movie).await.unwrap().match_status,
        "unmatched"
    );
    assert_eq!(db.match_targets(lib, false).await.unwrap().len(), 1);
    // A manual match is never demoted by an unreadable answer.
    db.mark_manual_match(movie).await.unwrap();
    db.mark_unreadable_answer(movie).await.unwrap();
    assert_eq!(db.item_detail(movie).await.unwrap().match_status, "manual");
}

#[tokio::test]
async fn response_cache_expires() {
    let db = Database::open_in_memory().await.unwrap();
    db.cache_put("tvmaze", "/shows/1", "{\"id\":1}", 3600)
        .await
        .unwrap();
    assert_eq!(
        db.cache_get("tvmaze", "/shows/1").await.unwrap().as_deref(),
        Some("{\"id\":1}")
    );
    db.cache_put("tvmaze", "/shows/2", "{}", -1).await.unwrap();
    assert!(db.cache_get("tvmaze", "/shows/2").await.unwrap().is_none());
    assert_eq!(db.cache_purge_expired().await.unwrap(), 1);
}

#[tokio::test]
async fn person_pages_list_every_credit_once() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let villeneuve = |role: &str| CreditInput {
        name: "Denis Villeneuve".into(),
        role: role.into(),
        character: None,
        provider: Some("tmdb".into()),
        external_id: Some("137427".into()),
    };
    let mut ids = vec![];
    for (title, year, credits) in [
        ("Arrival", 2016, vec![villeneuve("director")]),
        (
            "Enemy",
            2013,
            vec![villeneuve("director"), villeneuve("writer")],
        ),
    ] {
        let f = file(&db, lib, folder, &format!("/m/{title}.mkv")).await;
        let id = db
            .place_file(
                lib,
                f,
                &ItemPlacement::Movie {
                    title: title.into(),
                    year: Some(year),
                },
            )
            .await
            .unwrap();
        db.apply_metadata(
            id,
            &ItemMetadata {
                credits,
                ..Default::default()
            },
            true,
        )
        .await
        .unwrap();
        ids.push(id);
    }
    let person_id = db.item_detail(ids[0]).await.unwrap().credits[0].person_id;
    let p = db.person(person_id).await.unwrap();
    assert_eq!(p.name, "Denis Villeneuve");
    assert_eq!(p.external_id.as_deref(), Some("137427"));
    let credits: Vec<(&str, &str)> = p
        .credits
        .iter()
        .map(|c| (c.item.title.as_str(), c.role.as_str()))
        .collect();
    assert_eq!(
        credits,
        [("Arrival", "director"), ("Enemy", "director, writer")],
        "newest first, one entry per item"
    );
    let filtered = db
        .list_items(&ItemQuery {
            person_id: Some(person_id),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(filtered.len(), 2);
    assert!(db.person(9999).await.is_err());
}

#[tokio::test]
async fn nfo_fields_win_over_providers_until_the_file_changes() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let f = file(&db, lib, folder, "/m/Arrival.2016.mkv").await;
    let movie = db
        .place_file(
            lib,
            f,
            &ItemPlacement::Movie {
                title: "Arrival".into(),
                year: Some(2016),
            },
        )
        .await
        .unwrap();
    // An earlier manual edit locked the overview.
    db.edit_item(
        movie,
        &ItemEdit {
            overview: Some("Typed in the app".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let nfo = ItemMetadata {
        overview: Some("From movie.nfo".into()),
        genres: Some(vec!["Drama".into()]),
        external_ids: vec![("imdb".into(), "tt2543164".into())],
        ..Default::default()
    };
    assert!(db.apply_local_metadata(movie, &nfo, "1-10").await.unwrap());
    // The same file again changes nothing.
    assert!(!db.apply_local_metadata(movie, &nfo, "1-10").await.unwrap());

    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.summary.overview.as_deref(), Some("From movie.nfo"));
    assert_eq!(d.genres, ["Drama"]);
    assert!(d.locked_fields.iter().any(|f| f == "genres"));
    assert!(d.locked_fields.iter().any(|f| f == "overview"));
    assert_eq!(
        db.external_id(movie, "imdb").await.unwrap().as_deref(),
        Some("tt2543164")
    );

    // A provider fills in what the NFO left out, and nothing else.
    let provider = ItemMetadata {
        overview: Some("Provider overview".into()),
        tagline: Some("Why are they here?".into()),
        genres: Some(vec!["Science Fiction".into()]),
        ..Default::default()
    };
    db.apply_metadata(movie, &provider, true).await.unwrap();
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.summary.overview.as_deref(), Some("From movie.nfo"));
    assert_eq!(d.genres, ["Drama"]);
    assert_eq!(d.tagline.as_deref(), Some("Why are they here?"));

    // An edited NFO applies again.
    let edited = ItemMetadata {
        overview: Some("Edited movie.nfo".into()),
        ..Default::default()
    };
    assert!(
        db.apply_local_metadata(movie, &edited, "2-12")
            .await
            .unwrap()
    );
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.summary.overview.as_deref(), Some("Edited movie.nfo"));
}
