//! Deleting a library takes everything indexed in it, for every user, and
//! nothing else.

use kinora_core::LibraryKind;
use kinora_db::{
    CreditInput, Database, FileRecord, ItemEdit, ItemMetadata, ItemPlacement, LocationEntry,
    PositionUpdate,
};

async fn movie(db: &Database, lib: i64, folder: i64, path: &str, title: &str) -> i64 {
    let file = db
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
    db.place_file(
        lib,
        file,
        &ItemPlacement::Movie {
            title: title.into(),
            year: Some(1995),
        },
    )
    .await
    .unwrap()
}

async fn count(db: &Database, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db.pool()).await.unwrap()
}

async fn stop_at(db: &Database, location: &str) {
    db.save_position(&PositionUpdate {
        location,
        position_ms: 60_000,
        duration_ms: Some(600_000),
        ..Default::default()
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn deleting_a_library_takes_its_own_things_and_nothing_else() {
    let db = Database::open_in_memory().await.unwrap();
    let kind = LibraryKind::Movies;
    let gone = db.create_library("Gone", kind).await.unwrap().id;
    let kept = db.create_library("Kept", kind).await.unwrap().id;
    let gone_folder = db.add_library_folder(gone, "/gone").await.unwrap().id;
    let kept_folder = db.add_library_folder(kept, "/kept").await.unwrap().id;
    let a = movie(&db, gone, gone_folder, "/gone/Heat.mkv", "Heat").await;
    let b = movie(&db, kept, kept_folder, "/kept/Ronin.mkv", "Ronin").await;

    // Another account has its own state for the same items.
    let other: i64 = sqlx::query_scalar(
        "INSERT INTO users (name, created_at) VALUES ('second', 0) RETURNING id",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    let second = db.for_user(other);

    let person = |name: &str, id: &str| CreditInput {
        name: name.into(),
        role: "actor".into(),
        character: None,
        provider: Some("tmdb".into()),
        external_id: Some(id.into()),
    };
    for (item, genre, own) in [
        (a, "Heist", person("Val", "1")),
        (b, "Spy", person("Jean", "2")),
    ] {
        db.apply_metadata(
            item,
            &ItemMetadata {
                genres: Some(vec!["Crime".into(), genre.into()]),
                credits: vec![person("Robert", "3"), own],
                external_ids: vec![("tmdb".into(), item.to_string())],
                ..Default::default()
            },
            true,
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO artwork (item_id, kind, source, local_path, is_selected) VALUES (?, 'poster', 'tmdb', 'x.jpg', 1)")
            .bind(item)
            .execute(db.pool())
            .await
            .unwrap();
        for user in [&db, &second] {
            user.set_favorite(item, true).await.unwrap();
        }
    }
    db.edit_item(
        a,
        &ItemEdit {
            tagline: Some("t".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for user in [&db, &second] {
        for location in ["/gone/Heat.mkv", "/kept/Ronin.mkv", "/loose/clip.mkv"] {
            stop_at(user, location).await;
            user.start_history(location, Some(location)).await.unwrap();
        }
    }
    let collection = db.create_collection("Mixed", None, None).await.unwrap();
    db.add_to_collection(collection, &[a, b]).await.unwrap();
    let playlist = db.create_playlist("Mixed", None).await.unwrap();
    db.add_to_playlist(playlist, &[a, b]).await.unwrap();
    db.add_locations_to_playlist(
        playlist,
        &[LocationEntry {
            location: "/loose/clip.mkv".into(),
            title: Some("Clip".into()),
        }],
    )
    .await
    .unwrap();

    db.delete_library(gone).await.unwrap();

    // Gone, for both accounts.
    assert!(db.item_detail(a).await.is_err());
    for user in [&db, &second] {
        assert!(user.get_position("/gone/Heat.mkv").await.unwrap().is_none());
    }
    for (what, sql) in [
        (
            "files",
            "SELECT COUNT(*) FROM media_files WHERE path LIKE '/gone%'",
        ),
        (
            "state",
            "SELECT COUNT(*) FROM user_item_data WHERE item_id NOT IN (SELECT id FROM media_items)",
        ),
        (
            "artwork",
            "SELECT COUNT(*) FROM artwork WHERE item_id NOT IN (SELECT id FROM media_items)",
        ),
        (
            "search",
            "SELECT COUNT(*) FROM media_items_fts WHERE media_items_fts MATCH 'heat'",
        ),
        ("genre", "SELECT COUNT(*) FROM genres WHERE name = 'Heist'"),
        ("person", "SELECT COUNT(*) FROM people WHERE name = 'Val'"),
        ("dangling", "SELECT COUNT(*) FROM pragma_foreign_key_check"),
    ] {
        assert_eq!(count(&db, sql).await, 0, "{what} left behind");
    }

    // Kept: the other library, what both shared, loose files and the log.
    let d = db.item_detail(b).await.unwrap();
    assert!(d.summary.favorite);
    assert_eq!((d.files.len(), d.credits.len(), d.genres.len()), (1, 2, 2));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM artwork").await, 1);
    let items = db.collection_items(collection).await.unwrap();
    assert_eq!(items.iter().map(|i| i.id).collect::<Vec<_>>(), [b]);
    let entries = db.playlist_entries(playlist).await.unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].item.as_ref().unwrap().id, b);
    assert_eq!(entries[1].location.as_deref(), Some("/loose/clip.mkv"));
    for user in [&db, &second] {
        for location in ["/kept/Ronin.mkv", "/loose/clip.mkv"] {
            assert!(
                user.get_position(location).await.unwrap().is_some(),
                "{location}"
            );
        }
        let history = user.all_history().await.unwrap();
        assert_eq!(history.len(), 3, "the log of what was played stays");
        for h in history {
            let item = (h.location == "/kept/Ronin.mkv").then_some(b);
            assert_eq!(h.item_id, item, "{}", h.location);
        }
    }

    assert!(db.delete_library(gone).await.is_err(), "already deleted");
}
