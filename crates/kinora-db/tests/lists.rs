//! Collections and playlists, manual and smart.

use kinora_core::LibraryKind;
use kinora_db::{Database, FileRecord, ItemPlacement, ItemQuery, LocationEntry};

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

fn movie(title: &str, year: i32) -> ItemPlacement {
    ItemPlacement::Movie {
        title: title.into(),
        year: Some(year),
    }
}

async fn movies() -> (Database, i64, Vec<i64>) {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let mut ids = vec![];
    for (t, y) in [
        ("Alpha", 1984),
        ("Bravo", 1999),
        ("Charlie", 2010),
        ("Delta", 2021),
    ] {
        ids.push(place(&db, lib, folder, &format!("/m/{t}.mkv"), movie(t, y)).await);
    }
    (db, folder, ids)
}

fn titles(items: &[kinora_db::ItemSummary]) -> Vec<&str> {
    items.iter().map(|i| i.title.as_str()).collect()
}

#[tokio::test]
async fn manual_collections_keep_their_order_and_ignore_duplicates() {
    let (db, _, ids) = movies().await;
    let c = db
        .create_collection("Night Films", Some("For late evenings"), None)
        .await
        .unwrap();
    assert_eq!(
        db.add_to_collection(c, &[ids[2], ids[0], ids[2], 999])
            .await
            .unwrap(),
        2
    );
    assert_eq!(db.add_to_collection(c, &[ids[0], ids[3]]).await.unwrap(), 1);
    assert_eq!(
        titles(&db.collection_items(c).await.unwrap()),
        ["Charlie", "Alpha", "Delta"]
    );
    let s = db.collection(c).await.unwrap();
    assert_eq!((s.kind.as_str(), s.item_count), ("manual", 3));
    assert_eq!(
        db.collections_of_item(ids[0]).await.unwrap(),
        [(c, "Night Films".to_string())]
    );

    db.remove_from_collection(c, ids[0]).await.unwrap();
    assert_eq!(
        titles(&db.collection_items(c).await.unwrap()),
        ["Charlie", "Delta"]
    );
    db.update_collection(c, Some("Late Films"), None, None)
        .await
        .unwrap();
    let s = db.collection(c).await.unwrap();
    assert_eq!(
        (s.name.as_str(), s.description.as_deref()),
        ("Late Films", Some("For late evenings"))
    );
    assert!(
        db.update_collection(c, None, None, Some(&ItemQuery::default()))
            .await
            .is_err(),
        "manual has no filter"
    );
    assert!(db.create_collection("  ", None, None).await.is_err());
    db.delete_collection(c).await.unwrap();
    assert!(db.collection(c).await.is_err());
}

#[tokio::test]
async fn smart_collections_follow_the_library() {
    let (db, folder, _) = movies().await;
    let filter = ItemQuery {
        kinds: vec!["movie".into()],
        min_year: Some(2000),
        sort: kinora_db::ItemSort::Year,
        ..Default::default()
    };
    let c = db
        .create_collection("This century", None, Some(&filter))
        .await
        .unwrap();
    assert_eq!(
        titles(&db.collection_items(c).await.unwrap()),
        ["Charlie", "Delta"]
    );
    assert!(
        db.add_to_collection(c, &[1]).await.is_err(),
        "smart collections are not edited by hand"
    );

    // A new film appears in the collection without any bookkeeping.
    let lib = db.list_libraries().await.unwrap()[0].id;
    place(&db, lib, folder, "/m/Echo.mkv", movie("Echo", 2015)).await;
    assert_eq!(
        titles(&db.collection_items(c).await.unwrap()),
        ["Charlie", "Echo", "Delta"]
    );

    let narrower = ItemQuery {
        min_year: Some(2020),
        ..filter
    };
    db.update_collection(c, None, None, Some(&narrower))
        .await
        .unwrap();
    assert_eq!(db.collection(c).await.unwrap().item_count, 1);
    assert_eq!(db.list_collections().await.unwrap().len(), 1);
}

#[tokio::test]
async fn standard_playlists_hold_items_and_files_in_order() {
    let (db, _, ids) = movies().await;
    let p = db.create_playlist("Weekend", None).await.unwrap();
    assert_eq!(db.add_to_playlist(p, &[ids[1], ids[0]]).await.unwrap(), 2);
    // A file outside the library, and a path that is a library file.
    let added = db
        .add_locations_to_playlist(
            p,
            &[
                LocationEntry {
                    location: "https://example.org/stream.m3u8".into(),
                    title: Some("Live stream".into()),
                },
                LocationEntry {
                    location: "/m/Delta.mkv".into(),
                    title: None,
                },
                LocationEntry {
                    location: "  ".into(),
                    title: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(added, 2);
    let entries = db.playlist_entries(p).await.unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(names, ["Bravo", "Alpha", "Live stream", "Delta"]);
    assert!(entries[2].item.is_none() && entries[2].location.is_some());
    assert_eq!(
        entries[3].item.as_ref().map(|i| i.id),
        Some(ids[3]),
        "library path stored as the item"
    );

    // Move "Live stream" to the front, then remove "Alpha".
    db.move_playlist_entry(p, entries[2].id.unwrap(), 0)
        .await
        .unwrap();
    db.remove_playlist_entry(p, entries[1].id.unwrap())
        .await
        .unwrap();
    let entries = db.playlist_entries(p).await.unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(names, ["Live stream", "Bravo", "Delta"]);
    assert_eq!(
        entries.iter().map(|e| e.position).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(db.playlist(p).await.unwrap().entry_count, 3);

    // Deleting a library item removes its entries.
    sqlx::query("DELETE FROM media_items WHERE id = ?")
        .bind(ids[1])
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(db.playlist_entries(p).await.unwrap().len(), 2);
    db.delete_playlist(p).await.unwrap();
    assert!(db.playlist(p).await.is_err());
}

#[tokio::test]
async fn albums_expand_into_tracks_and_smart_playlists_use_rules() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Music", LibraryKind::Music)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/a").await.unwrap().id;
    let mut track = 0;
    for (album, title) in [("Tides", "Two"), ("Tides", "One"), ("Shores", "Three")] {
        track += 1;
        place(
            &db,
            lib,
            folder,
            &format!("/a/{title}.flac"),
            ItemPlacement::Track {
                artist: "The Lanterns".into(),
                album: album.into(),
                title: title.into(),
                track: Some(if title == "One" { 1 } else { 2 }),
                disc: None,
                year: Some(2020),
                genre: None,
            },
        )
        .await;
    }
    assert_eq!(track, 3);
    let albums = db
        .list_items(&ItemQuery {
            kinds: vec!["album".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    let tides = albums.iter().find(|a| a.title == "Tides").unwrap().id;
    let p = db.create_playlist("Mix", None).await.unwrap();
    assert_eq!(db.add_to_playlist(p, &[tides]).await.unwrap(), 2);
    let names: Vec<String> = db
        .playlist_entries(p)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(names, ["One", "Two"]);

    let rules = ItemQuery {
        kinds: vec!["track".into()],
        ..Default::default()
    };
    let smart = db
        .create_playlist("All tracks", Some(&rules))
        .await
        .unwrap();
    let entries = db.playlist_entries(smart).await.unwrap();
    assert_eq!(entries.len(), 3);
    assert!(entries.iter().all(|e| e.id.is_none()));
    assert!(db.add_to_playlist(smart, &[tides]).await.is_err());
    assert_eq!(db.list_playlists().await.unwrap().len(), 2);
}

#[tokio::test]
async fn provider_collections_follow_metadata() {
    use kinora_db::{ItemMetadata, ProviderCollection};
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Movies", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let mut ids = vec![];
    for (title, year) in [("Aliens", 1986), ("Alien", 1979), ("Heat", 1995)] {
        let f = db
            .upsert_file(&FileRecord {
                library_id: lib,
                folder_id: Some(folder),
                path: format!("/m/{title}.mkv"),
                size_bytes: 1,
                modified_at: 1,
                kind: "video".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        ids.push(
            db.place_file(
                lib,
                f,
                &ItemPlacement::Movie {
                    title: title.into(),
                    year: Some(year),
                },
            )
            .await
            .unwrap(),
        );
    }
    let alien_set = |id: &str, name: &str| ItemMetadata {
        collection: Some(ProviderCollection {
            provider: "tmdb".into(),
            external_id: id.into(),
            name: name.into(),
        }),
        ..Default::default()
    };
    db.apply_metadata(ids[0], &alien_set("8091", "Alien Collection"), true)
        .await
        .unwrap();
    // One film is no series yet.
    assert!(db.list_collections().await.unwrap().is_empty());
    db.apply_metadata(ids[1], &alien_set("8091", "Alien Collection"), true)
        .await
        .unwrap();
    let list = db.list_collections().await.unwrap();
    assert_eq!(list.len(), 1);
    let c = &list[0];
    assert_eq!(
        (c.kind.as_str(), c.provider.as_deref()),
        ("provider", Some("tmdb"))
    );
    let titles: Vec<String> = db
        .collection_items(c.id)
        .await
        .unwrap()
        .into_iter()
        .map(|i| i.title)
        .collect();
    assert_eq!(titles, ["Alien", "Aliens"], "ordered by year");
    // Hand-picking into a provider collection is refused.
    assert!(db.add_to_collection(c.id, &[ids[2]]).await.is_err());

    // A name the user chose survives the next refresh.
    db.update_collection(c.id, Some("Ripley"), None, None)
        .await
        .unwrap();
    db.apply_metadata(ids[0], &alien_set("8091", "Alien Collection"), true)
        .await
        .unwrap();
    assert_eq!(db.collection(c.id).await.unwrap().name, "Ripley");

    // Moving to another series of the same provider leaves the first.
    db.apply_metadata(ids[0], &alien_set("999", "Other"), true)
        .await
        .unwrap();
    assert_eq!(db.collection_items(c.id).await.unwrap().len(), 1);
    db.apply_metadata(ids[0], &alien_set("8091", "Alien Collection"), true)
        .await
        .unwrap();

    // Fix match clears provider collections.
    db.clear_match(ids[1]).await.unwrap();
    assert_eq!(db.collection_items(c.id).await.unwrap().len(), 1);
    db.apply_metadata(ids[1], &alien_set("8091", "Alien Collection"), true)
        .await
        .unwrap();

    // Deleting hides it for good; a refresh does not bring it back.
    db.delete_collection(c.id).await.unwrap();
    db.apply_metadata(ids[1], &alien_set("8091", "Alien Collection"), true)
        .await
        .unwrap();
    assert!(
        db.list_collections()
            .await
            .unwrap()
            .iter()
            .all(|x| x.id != c.id)
    );
    assert!(db.collections_of_item(ids[1]).await.unwrap().is_empty());
}

#[tokio::test]
async fn smart_lists_count_every_match_but_list_a_capped_number() {
    let (db, _, _) = movies().await;
    let lib = db.list_libraries().await.unwrap()[0].id;
    // 1200 more films of one minute each, after the four in sort order.
    sqlx::query(
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 1200)
         INSERT INTO media_items (library_id, kind, title, sort_title, runtime_ms, added_at, updated_at)
         SELECT ?1, 'movie', 'Film ' || x, 'film ' || printf('%04d', x), 60000, x, x FROM n",
    )
    .bind(lib)
    .execute(db.pool())
    .await
    .unwrap();
    let all = ItemQuery {
        kinds: vec!["movie".into()],
        sort: kinora_db::ItemSort::Title,
        ..Default::default()
    };

    let c = db
        .create_collection("Everything", None, Some(&all))
        .await
        .unwrap();
    let summary = db.collection(c).await.unwrap();
    assert_eq!(summary.item_count, 1204, "the count is not capped");
    assert_eq!(summary.posters.len(), 0);
    let listed = db.collection_items(c).await.unwrap();
    assert_eq!(listed.len() as i64, kinora_db::SMART_LIMIT);
    assert_eq!(listed[0].title, "Alpha");

    // A limit in the rules is part of the collection's definition.
    let fifty = ItemQuery {
        limit: Some(50),
        ..all.clone()
    };
    let c50 = db
        .create_collection("Fifty", None, Some(&fifty))
        .await
        .unwrap();
    assert_eq!(db.collection(c50).await.unwrap().item_count, 50);
    assert_eq!(db.collection_items(c50).await.unwrap().len(), 50);
    // A limit above the cap is refused now, but one stored before still works.
    let few = ItemQuery {
        min_year: Some(2000),
        limit: Some(1000),
        ..all.clone()
    };
    let cf = db.create_collection("Few", None, Some(&few)).await.unwrap();
    sqlx::query(
        "UPDATE collections SET filter_json = json_set(filter_json, '$.limit', 5000) WHERE id = ?",
    )
    .bind(cf)
    .execute(db.pool())
    .await
    .unwrap();
    db.update_collection(cf, Some("A few"), None, None)
        .await
        .unwrap();
    assert_eq!(db.collection(cf).await.unwrap().item_count, 2);

    let p = db.create_playlist("Everything", Some(&all)).await.unwrap();
    let summary = db.playlist(p).await.unwrap();
    assert_eq!(summary.entry_count, 1204);
    assert_eq!(
        db.playlist_entries(p).await.unwrap().len() as i64,
        kinora_db::SMART_LIMIT
    );
    // Alpha to Delta have no runtime; the 996 films after them play.
    assert_eq!(summary.duration_ms, 996 * 60_000);
}

#[tokio::test]
async fn rules_that_cannot_be_meant_are_refused() {
    use serde_json::json;
    let (db, _, _) = movies().await;
    let good = json!({ "kinds": ["movie"], "minYear": 1990, "maxYear": 1999, "limit": 1000 });
    let rules = kinora_db::parse_rules(&good).unwrap();
    let c = db.create_collection("C", None, Some(&rules)).await.unwrap();
    let p = db.create_playlist("P", Some(&rules)).await.unwrap();
    for (rules, message) in [
        (json!({}), "at least one rule"),
        (
            json!({ "sort": "year", "descending": true }),
            "at least one rule",
        ),
        (json!({ "genre": " " }), "at least one rule"),
        (
            json!({ "kinds": ["movie"], "mood": "sad" }),
            "unknown rule: mood",
        ),
        (
            json!({ "kinds": ["movie"], "offset": 10 }),
            "unknown rule: offset",
        ),
        (
            json!({ "kinds": ["hologram"] }),
            "unknown kind of item: hologram",
        ),
        (
            json!({ "minYear": 2001, "maxYear": 1999 }),
            "after the last year",
        ),
        (
            json!({ "minYear": 0, "maxYear": 9999 }),
            "between 1800 and 2200",
        ),
        (json!({ "maxYear": -5 }), "between 1800 and 2200"),
        (
            json!({ "kinds": ["movie"], "limit": 1001 }),
            "between 1 and 1000",
        ),
        (
            json!({ "kinds": ["movie"], "limit": 0 }),
            "between 1 and 1000",
        ),
        (json!({ "kinds": "movie" }), "not readable"),
        (json!({ "minYear": "old" }), "not readable"),
        (json!({ "minYear": 1e30 }), "not readable"),
        (json!(["movie"]), "not readable"),
    ] {
        let e = kinora_db::parse_rules(&rules).unwrap_err().to_string();
        assert!(e.contains(message), "{rules}: {e}");
        // The same when the rules arrive some other way.
        if let Ok(q) = serde_json::from_value::<ItemQuery>(rules.clone())
            && !message.starts_with("unknown rule")
        {
            for r in [
                db.create_collection("X", None, Some(&q)).await.err(),
                db.create_playlist("X", Some(&q)).await.err(),
                db.update_collection(c, None, None, Some(&q)).await.err(),
                db.update_playlist(p, None, Some(&q)).await.err(),
            ] {
                assert!(r.unwrap().to_string().contains(message), "{rules}");
            }
        }
    }
    // Nothing was made or changed.
    assert_eq!(db.list_collections().await.unwrap().len(), 1);
    assert_eq!(db.list_playlists().await.unwrap().len(), 1);
    assert_eq!(db.collection(c).await.unwrap().filter, Some(rules.clone()));
    assert_eq!(db.playlist(p).await.unwrap().rules, Some(rules));
}

#[tokio::test]
async fn a_file_name_ending_in_a_space_keeps_it() {
    let db = Database::open_in_memory().await.unwrap();
    let p = db.create_playlist("P", None).await.unwrap();
    let entry = |l: &str| kinora_db::LocationEntry {
        location: l.into(),
        title: None,
    };
    db.add_locations_to_playlist(
        p,
        &[
            entry("/m/odd "),
            entry(" https://example.org/s "),
            entry("  "),
        ],
    )
    .await
    .unwrap();
    let got: Vec<_> = db
        .playlist_entries(p)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.location.unwrap())
        .collect();
    assert_eq!(got, ["/m/odd ", "https://example.org/s"]);
}
