//! The library model end to end: files → items → browsing → user state.

use kinora_core::LibraryKind;
use kinora_db::{
    Database, FileRecord, ItemEdit, ItemPlacement, ItemQuery, ItemSort, PositionUpdate,
    StreamRecord,
};

async fn file(db: &Database, lib: i64, folder: i64, path: &str, height: Option<i64>) -> i64 {
    db.upsert_file(&FileRecord {
        library_id: lib,
        folder_id: Some(folder),
        path: path.into(),
        size_bytes: 1000,
        modified_at: 1,
        kind: "video".into(),
        duration_ms: Some(3_600_000),
        height,
        width: height.map(|h| h * 16 / 9),
        streams: vec![StreamRecord {
            stream_index: 0,
            kind: "video".into(),
            codec: Some("h264".into()),
            height,
            ..Default::default()
        }],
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
async fn movies_merge_versions_and_browse() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;

    let a = file(&db, lib, folder, "/m/Arrival.2016.1080p.mkv", Some(1080)).await;
    let b = file(&db, lib, folder, "/m/Arrival.2016.2160p.mkv", Some(2160)).await;
    let c = file(&db, lib, folder, "/m/The Thing (1982).mkv", Some(720)).await;
    let arrival = ItemPlacement::Movie {
        title: "Arrival".into(),
        year: Some(2016),
    };
    let id1 = db.place_file(lib, a, &arrival).await.unwrap();
    let id2 = db.place_file(lib, b, &arrival).await.unwrap();
    assert_eq!(id1, id2, "two versions are one movie");
    db.place_file(
        lib,
        c,
        &ItemPlacement::Movie {
            title: "The Thing".into(),
            year: Some(1982),
        },
    )
    .await
    .unwrap();

    let movies = db
        .list_items(&ItemQuery {
            library_id: Some(lib),
            kinds: vec!["movie".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    let titles: Vec<_> = movies.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(titles, ["Arrival", "The Thing"], "sorted ignoring 'The'");
    assert_eq!(movies[0].height, Some(2160));
    assert_eq!(movies[0].runtime_ms, Some(3_600_000));

    // The best file plays.
    assert_eq!(
        db.playable_file(id1).await.unwrap().1,
        "/m/Arrival.2016.2160p.mkv"
    );

    // Filters and search.
    let uhd = db
        .list_items(&ItemQuery {
            kinds: vec!["movie".into()],
            min_height: Some(2000),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(uhd.len(), 1);
    let found = db
        .list_items(&ItemQuery {
            search: Some("thi".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(found[0].title, "The Thing");
    let old = db
        .list_items(&ItemQuery {
            kinds: vec!["movie".into()],
            max_year: Some(2000),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(old.len(), 1);

    // Missing files keep the item but flag it.
    db.mark_files_missing(&[c]).await.unwrap();
    let thing = db
        .list_items(&ItemQuery {
            search: Some("thing".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(thing[0].missing);
    assert!(db.playable_file(thing[0].id).await.is_err());

    // Detail page.
    let d = db.item_detail(id1).await.unwrap();
    assert_eq!(d.files.len(), 2);
    assert_eq!(d.files[0].file.height, Some(2160));
    assert_eq!(d.files[0].streams[0].codec.as_deref(), Some("h264"));
}

#[tokio::test]
async fn tv_hierarchy_watched_state_and_next_up() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let mut eps = vec![];
    for (s, e) in [(1, 1), (1, 2), (1, 3), (2, 1)] {
        let f = file(
            &db,
            lib,
            folder,
            &format!("/tv/Show/S0{s}E0{e}.mkv"),
            Some(1080),
        )
        .await;
        eps.push(db.place_file(lib, f, &episode("Show", s, e)).await.unwrap());
    }
    let shows = db
        .list_items(&ItemQuery {
            kinds: vec!["show".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(shows.len(), 1);
    assert_eq!((shows[0].child_count, shows[0].unwatched_count), (2, 4));
    let seasons = db
        .list_items(&ItemQuery {
            parent_id: Some(shows[0].id),
            sort: ItemSort::Number,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        seasons.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
        ["Season 1", "Season 2"]
    );
    let s1 = db
        .list_items(&ItemQuery {
            parent_id: Some(seasons[0].id),
            sort: ItemSort::Number,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(s1.len(), 3);
    assert_eq!(s1[0].parent_title.as_deref(), Some("Show"));

    // The series card also works before the viewer has any history.
    assert_eq!(
        db.next_for_show(shows[0].id).await.unwrap().unwrap().id,
        eps[0]
    );
    // Nothing watched → no next up.
    assert!(db.next_up(10).await.unwrap().is_empty());
    db.set_watched(eps[0], true).await.unwrap();
    assert_eq!(
        db.next_for_show(shows[0].id).await.unwrap().unwrap().id,
        eps[1]
    );
    let next = db.next_up(10).await.unwrap();
    assert_eq!(next[0].id, eps[1]);

    // Whole season watched.
    db.set_watched(seasons[0].id, true).await.unwrap();
    let next = db.next_up(10).await.unwrap();
    assert_eq!(next[0].id, eps[3], "continues into season 2");
    assert_eq!(
        db.next_for_show(shows[0].id).await.unwrap().unwrap().id,
        eps[3]
    );
    let show = db.item_summary(shows[0].id).await.unwrap();
    assert_eq!(show.unwatched_count, 1);
    db.set_watched(shows[0].id, false).await.unwrap();
    assert_eq!(
        db.item_summary(shows[0].id).await.unwrap().unwatched_count,
        4
    );

    // Detail of an episode lists its parents.
    let d = db.item_detail(eps[3]).await.unwrap();
    assert_eq!(
        d.ancestors
            .iter()
            .map(|a| a.title.as_str())
            .collect::<Vec<_>>(),
        ["Show", "Season 2"]
    );
}

#[tokio::test]
async fn progress_history_and_watched_from_playback() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let f = file(&db, lib, folder, "/m/Film.mkv", Some(1080)).await;
    let item = db
        .place_file(
            lib,
            f,
            &ItemPlacement::Movie {
                title: "Film".into(),
                year: None,
            },
        )
        .await
        .unwrap();

    // A resume point saved by path is linked to the library file.
    db.save_position(&PositionUpdate {
        location: "/m/Film.mkv",
        position_ms: 60_000,
        duration_ms: Some(3_600_000),
        ..Default::default()
    })
    .await
    .unwrap();
    assert_eq!(
        db.item_summary(item).await.unwrap().position_ms,
        Some(60_000)
    );
    assert_eq!(db.items_in_progress(10).await.unwrap()[0].id, item);

    // Finishing playback marks the item watched.
    let h = db.start_history("/m/Film.mkv", None).await.unwrap();
    db.finish_history(h, 3_600_000, Some(3_600_000), true, Some("Film"))
        .await
        .unwrap();
    let s = db.item_summary(item).await.unwrap();
    assert!(s.watched);
    assert_eq!(s.play_count, 1);
    assert_eq!(db.recent_history(1).await.unwrap()[0].item_id, Some(item));

    // A duplicate end notification and the server clearing other files
    // must not duplicate the viewing. A new history id is a genuine rewatch.
    db.finish_history(h, 3_600_000, Some(3_600_000), true, None)
        .await
        .unwrap();
    db.set_watched(item, true).await.unwrap();
    assert_eq!(db.item_summary(item).await.unwrap().play_count, 1);
    let next = db.start_history("/m/Film.mkv", None).await.unwrap();
    db.finish_history(next, 3_600_000, Some(3_600_000), true, None)
        .await
        .unwrap();
    assert_eq!(db.item_summary(item).await.unwrap().play_count, 2);

    // Marking watched clears the resume point.
    db.set_watched(item, true).await.unwrap();
    assert!(db.get_position("/m/Film.mkv").await.unwrap().is_none());

    db.set_favorite(item, true).await.unwrap();
    let favs = db
        .list_items(&ItemQuery {
            favorites_only: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(favs.len(), 1);
}

#[tokio::test]
async fn manual_edits_lock_fields() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let f = file(&db, lib, folder, "/m/x.mkv", None).await;
    let item = db
        .place_file(
            lib,
            f,
            &ItemPlacement::Movie {
                title: "Wrong".into(),
                year: None,
            },
        )
        .await
        .unwrap();
    db.edit_item(
        item,
        &ItemEdit {
            title: Some("Right".into()),
            year: Some(1999),
            genres: Some(vec!["Drama".into(), " ".into()]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let d = db.item_detail(item).await.unwrap();
    assert_eq!(
        (d.summary.title.as_str(), d.summary.year),
        ("Right", Some(1999))
    );
    assert_eq!(d.genres, ["Drama"]);
    assert_eq!(d.match_status, "manual");
    assert!(
        d.locked_fields.contains(&"title".to_string())
            && d.locked_fields.contains(&"year".to_string())
    );
    assert_eq!(db.genres(Some(lib)).await.unwrap(), ["Drama"]);
    assert!(
        db.edit_item(
            item,
            &ItemEdit {
                title: Some("  ".into()),
                ..Default::default()
            }
        )
        .await
        .is_err()
    );
    // Search follows the edit.
    assert_eq!(
        db.list_items(&ItemQuery {
            search: Some("right".into()),
            ..Default::default()
        })
        .await
        .unwrap()
        .len(),
        1
    );
}

#[tokio::test]
async fn music_and_pruning() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Music", LibraryKind::Music)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/music").await.unwrap().id;
    let track = |t: i32, title: &str| ItemPlacement::Track {
        artist: "ABBA".into(),
        album: "Arrival".into(),
        title: title.into(),
        track: Some(t),
        disc: None,
        year: Some(1976),
        genre: Some("Pop".into()),
    };
    let f1 = file(&db, lib, folder, "/music/1.flac", None).await;
    let f2 = file(&db, lib, folder, "/music/2.flac", None).await;
    db.place_file(lib, f1, &track(2, "Dancing Queen"))
        .await
        .unwrap();
    db.place_file(lib, f2, &track(1, "When I Kissed the Teacher"))
        .await
        .unwrap();
    let albums = db
        .list_items(&ItemQuery {
            kinds: vec!["album".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(albums[0].parent_title.as_deref(), Some("ABBA"));
    let tracks = db
        .list_items(&ItemQuery {
            parent_id: Some(albums[0].id),
            sort: ItemSort::Number,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(tracks[0].title, "When I Kissed the Teacher");
    assert_eq!(tracks[0].parent_title.as_deref(), Some("ABBA"));
    assert_eq!(db.genres(None).await.unwrap(), ["Pop"]);

    // Removing the folder deletes its files; pruning removes empty items.
    db.remove_library_folder(folder).await.unwrap();
    assert!(db.prune_empty_items(lib).await.unwrap() >= 4);
    assert!(
        db.list_items(&ItemQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_chosen_version_plays_until_it_goes_missing() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let hd = file(&db, lib, folder, "/m/Arrival.2016.1080p.mkv", Some(1080)).await;
    let uhd = file(&db, lib, folder, "/m/Arrival.2016.2160p.mkv", Some(2160)).await;
    let other = file(&db, lib, folder, "/m/Heat.1995.mkv", Some(720)).await;
    let arrival = ItemPlacement::Movie {
        title: "Arrival".into(),
        year: Some(2016),
    };
    let id = db.place_file(lib, hd, &arrival).await.unwrap();
    db.place_file(lib, uhd, &arrival).await.unwrap();
    db.place_file(
        lib,
        other,
        &ItemPlacement::Movie {
            title: "Heat".into(),
            year: Some(1995),
        },
    )
    .await
    .unwrap();

    assert_eq!(db.playable_file(id).await.unwrap().0, uhd);
    db.set_preferred_file(id, Some(hd)).await.unwrap();
    assert_eq!(db.playable_file(id).await.unwrap().0, hd);
    let (rows, _) = db.queue_for_item(id).await.unwrap();
    assert_eq!(
        rows[0].path, "/m/Arrival.2016.1080p.mkv",
        "the queue uses the chosen version"
    );
    let files = db.item_detail(id).await.unwrap().files;
    assert_eq!(files[0].file.id, hd, "the chosen version is listed first");
    assert!(files[0].file.preferred && !files[1].file.preferred);

    assert!(
        db.set_preferred_file(id, Some(other)).await.is_err(),
        "a file of another item is not a version"
    );

    // A missing chosen version falls back to the best present file.
    db.mark_files_missing(&[hd]).await.unwrap();
    assert_eq!(db.playable_file(id).await.unwrap().0, uhd);

    db.set_preferred_file(id, None).await.unwrap();
    assert!(
        !db.item_detail(id)
            .await
            .unwrap()
            .files
            .iter()
            .any(|f| f.file.preferred)
    );
}

/// A page asked for after an item continues exactly where the full order
/// continues, for every sort and both directions, also where the sort's
/// terms are missing; an offset is not applied to such a page, and a page
/// after an item that is gone is empty.
#[tokio::test]
async fn a_page_after_an_item_continues_in_the_same_order() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    for (title, year) in [
        ("Alpha", Some(2001)),
        ("Beta", None),
        ("Gamma", Some(1999)),
        ("Delta", None),
        ("Epsilon", Some(2010)),
    ] {
        let f = file(&db, lib, folder, &format!("/m/{title}.mkv"), None).await;
        db.place_file(
            lib,
            f,
            &ItemPlacement::Movie {
                title: title.into(),
                year,
            },
        )
        .await
        .unwrap();
    }
    let query = ItemQuery {
        library_id: Some(lib),
        kinds: vec!["movie".into()],
        ..Default::default()
    };
    for sort in [
        ItemSort::Title,
        ItemSort::Added,
        ItemSort::Year,
        ItemSort::Rating,
        ItemSort::Number,
        ItemSort::LastPlayed,
    ] {
        for descending in [false, true] {
            let full: Vec<i64> = db
                .list_items(&ItemQuery {
                    sort,
                    descending,
                    limit: Some(100),
                    ..query.clone()
                })
                .await
                .unwrap()
                .iter()
                .map(|i| i.id)
                .collect();
            assert_eq!(full.len(), 5, "{sort:?}");
            let mut walked = Vec::new();
            let mut after = None;
            loop {
                // The offset is there to show that a page after a key
                // does not apply it.
                let page = db
                    .list_items(&ItemQuery {
                        sort,
                        descending,
                        limit: Some(2),
                        // A page that continues after a key ignores it.
                        offset: after.map(|_| 3),
                        after_id: after,
                        ..query.clone()
                    })
                    .await
                    .unwrap();
                if page.is_empty() {
                    break;
                }
                after = page.last().map(|i| i.id);
                walked.extend(page.iter().map(|i| i.id));
            }
            assert_eq!(walked, full, "{sort:?} {descending}");
        }
    }
    let gone = db
        .list_items(&ItemQuery {
            after_id: Some(i64::MAX),
            ..query.clone()
        })
        .await
        .unwrap();
    assert!(gone.is_empty(), "a page after a gone item is empty");
}

#[tokio::test]
async fn shows_with_one_title_and_different_years_stay_apart() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let mut n = 0;
    let mut show_of = async |year: Option<i32>, episode: i32| {
        n += 1;
        let file = db
            .upsert_file(&FileRecord {
                library_id: lib,
                folder_id: Some(folder),
                path: format!("/tv/{n}.mkv"),
                size_bytes: 1,
                modified_at: 1,
                kind: "video".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let placement = ItemPlacement::Episode {
            show: "Battlestar Galactica".into(),
            show_year: year,
            season: 1,
            episode,
            episode_end: None,
            title: None,
        };
        let id = db.place_file(lib, file, &placement).await.unwrap();
        db.item_detail(id).await.unwrap().ancestors[0].id
    };
    let old = show_of(Some(1978), 1).await;
    let new = show_of(Some(2004), 1).await;
    assert_ne!(old, new, "the remake is its own show");
    assert_eq!(show_of(Some(2004), 2).await, new);
    assert_eq!(show_of(Some(1978), 2).await, old);
    // A file that does not say goes with one of them, not to a third.
    let unknown = show_of(None, 3).await;
    assert!(unknown == old || unknown == new);

    // The provider counts the pilot: the show is from 2003 there. New files
    // named 2004 still find it, also after a rename.
    for (title, year) in [("Battlestar Galactica", 2003), ("BSG", 2001)] {
        db.apply_metadata(
            new,
            &kinora_db::ItemMetadata {
                title: Some(title.into()),
                year: Some(year),
                ..Default::default()
            },
            true,
        )
        .await
        .unwrap();
        assert_eq!(show_of(Some(2004), 4).await, new, "{title} {year}");
    }
    assert_eq!(show_of(Some(1978), 4).await, old);
}
