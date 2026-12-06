//! Accounts, sessions, and per-user state kept apart.

use kinora_core::LibraryKind;
use kinora_db::{Database, FileRecord, ItemPlacement, ItemQuery, LOCAL_USER_ID, PositionUpdate};

#[tokio::test]
async fn accounts_and_sessions() {
    let db = Database::open_in_memory().await.unwrap();
    assert!(
        !db.has_admin_with_password().await.unwrap(),
        "the local user has no password"
    );
    let ada = db
        .create_user(" Ada ", "$argon2id$hash-a", true)
        .await
        .unwrap();
    assert_eq!(
        (ada.name.as_str(), ada.is_admin, ada.has_password),
        ("Ada", true, true)
    );
    assert!(db.has_admin_with_password().await.unwrap());
    assert!(
        db.create_user("ADA", "x", false).await.is_err(),
        "names are unique ignoring case"
    );
    assert!(db.create_user("", "x", false).await.is_err());
    assert!(db.create_user("bad\nname", "x", false).await.is_err());

    let (user, hash) = db.user_for_sign_in("ada").await.unwrap().unwrap();
    assert_eq!((user.id, hash.as_str()), (ada.id, "$argon2id$hash-a"));
    assert!(
        db.user_for_sign_in("local").await.unwrap().is_none(),
        "the local user cannot sign in"
    );
    assert!(db.user_for_sign_in("nobody").await.unwrap().is_none());

    db.create_session(ada.id, b"token-hash-1", Some("test"), 3600)
        .await
        .unwrap();
    db.create_session(ada.id, b"token-hash-old", None, -1)
        .await
        .unwrap();
    assert_eq!(
        db.session_user(b"token-hash-1")
            .await
            .unwrap()
            .map(|u| u.id),
        Some(ada.id)
    );
    assert!(
        db.session_user(b"token-hash-old").await.unwrap().is_none(),
        "expired"
    );
    assert!(db.session_user(b"other").await.unwrap().is_none());
    // A sign-in unused for longer than the idle limit ends too.
    db.create_session(ada.id, b"token-hash-idle", None, 3600)
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET last_used_at = last_used_at - ? WHERE token_hash = ?")
        .bind(kinora_db::SESSION_IDLE_SECS + 10)
        .bind(&b"token-hash-idle"[..])
        .execute(db.pool())
        .await
        .unwrap();
    assert!(
        db.session_user(b"token-hash-idle").await.unwrap().is_none(),
        "idle"
    );
    assert_eq!(db.prune_sessions().await.unwrap(), 2);

    // A new password ends every session.
    db.set_password_hash(ada.id, "$argon2id$hash-b")
        .await
        .unwrap();
    assert!(db.session_user(b"token-hash-1").await.unwrap().is_none());
    db.create_session(ada.id, b"token-hash-2", None, 3600)
        .await
        .unwrap();
    db.delete_session(b"token-hash-2").await.unwrap();
    assert!(db.session_user(b"token-hash-2").await.unwrap().is_none());

    assert!(db.delete_user(LOCAL_USER_ID).await.is_err());
    assert!(db.set_password_hash(LOCAL_USER_ID, "x").await.is_err());
    db.create_session(ada.id, b"token-hash-3", None, 3600)
        .await
        .unwrap();
    // The last administrator who can sign in stays, or nobody could
    // manage the server.
    let err = db.delete_user(ada.id).await.unwrap_err();
    assert!(err.to_string().contains("last administrator"), "{err}");
    let grace = db
        .create_user("grace", "$argon2id$hash-g", true)
        .await
        .unwrap();
    db.delete_user(ada.id).await.unwrap();
    assert!(db.delete_user(grace.id).await.is_err());
    assert!(
        db.delete_user(9999)
            .await
            .unwrap_err()
            .to_string()
            .contains("not found")
    );
    assert!(
        db.session_user(b"token-hash-3").await.unwrap().is_none(),
        "sessions go with the user"
    );
    assert_eq!(db.list_users().await.unwrap().len(), 2);
}

#[tokio::test]
async fn each_user_has_their_own_watch_state() {
    let local = Database::open_in_memory().await.unwrap();
    let lib = local
        .create_library("M", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = local.add_library_folder(lib, "/m").await.unwrap().id;
    let file = local
        .upsert_file(&FileRecord {
            library_id: lib,
            folder_id: Some(folder),
            path: "/m/Heat (1995).mkv".into(),
            size_bytes: 1,
            modified_at: 1,
            kind: "video".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let item = local
        .place_file(
            lib,
            file,
            &ItemPlacement::Movie {
                title: "Heat".into(),
                year: Some(1995),
            },
        )
        .await
        .unwrap();
    let bea = local.create_user("Bea", "hash", false).await.unwrap();
    let theirs = local.for_user(bea.id);
    assert_eq!((local.user_id(), theirs.user_id()), (LOCAL_USER_ID, bea.id));

    theirs.set_watched(item, true).await.unwrap();
    theirs.set_favorite(item, true).await.unwrap();
    theirs
        .save_position(&PositionUpdate {
            location: "/m/Heat (1995).mkv",
            file_id: None,
            position_ms: 60_000,
            duration_ms: Some(600_000),
            audio_track: None,
            subtitle_track: None,
            subtitle_delay_ms: 0,
            audio_delay_ms: 0,
        })
        .await
        .unwrap();
    theirs
        .start_history("/m/Heat (1995).mkv", Some("Heat"))
        .await
        .unwrap();
    theirs.create_playlist("Bea's", None).await.unwrap();

    let mine = local.item_summary(item).await.unwrap();
    let hers = theirs.item_summary(item).await.unwrap();
    assert!(!mine.watched && !mine.favorite && mine.position_ms.is_none());
    assert!(hers.watched && hers.favorite);
    assert!(
        local
            .get_position("/m/Heat (1995).mkv")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        theirs
            .get_position("/m/Heat (1995).mkv")
            .await
            .unwrap()
            .unwrap()
            .position_ms,
        60_000
    );
    assert!(local.recent_history(10).await.unwrap().is_empty());
    assert_eq!(theirs.recent_history(10).await.unwrap().len(), 1);
    assert!(local.list_playlists().await.unwrap().is_empty());
    assert_eq!(theirs.list_playlists().await.unwrap().len(), 1);
    let favs = |db: Database| async move {
        db.list_items(&ItemQuery {
            favorites_only: true,
            ..Default::default()
        })
        .await
        .unwrap()
        .len()
    };
    assert_eq!(
        (favs(local.clone()).await, favs(theirs.clone()).await),
        (0, 1)
    );
}

#[tokio::test]
async fn remote_servers_are_saved_without_tokens() {
    let db = Database::open_in_memory().await.unwrap();
    let s = db
        .add_remote_server(
            "Living room",
            "http://192.168.1.5:8686",
            "ada",
            "remote-server-1",
        )
        .await
        .unwrap();
    assert_eq!(s.credential_ref, "remote-server-1");
    let json = serde_json::to_string(&s).unwrap();
    assert!(
        !json.contains("remote-server-1"),
        "the keychain reference stays out of the UI: {json}"
    );
    assert!(
        db.add_remote_server("Again", "http://192.168.1.5:8686", "bea", "x")
            .await
            .is_err()
    );
    assert!(
        db.add_remote_server(" ", "http://h:1", "bea", "x")
            .await
            .is_err()
    );
    db.set_remote_server_credential(s.id, "remote-server-2")
        .await
        .unwrap();
    assert_eq!(
        db.list_remote_servers().await.unwrap()[0].credential_ref,
        "remote-server-2"
    );
    assert_eq!(s.stream_max_height, None, "the original file by default");
    assert_eq!(
        db.set_remote_stream_quality(s.id, Some(720))
            .await
            .unwrap()
            .stream_max_height,
        Some(720)
    );
    assert!(db.set_remote_stream_quality(s.id, Some(100)).await.is_err());
    assert!(db.set_remote_stream_quality(999, None).await.is_err());
    assert_eq!(
        db.set_remote_stream_quality(s.id, None)
            .await
            .unwrap()
            .stream_max_height,
        None
    );
    db.remove_remote_server(s.id).await.unwrap();
    assert!(db.list_remote_servers().await.unwrap().is_empty());
    assert!(db.remove_remote_server(s.id).await.is_err());
}

#[tokio::test]
async fn downloads_track_progress_and_go_with_their_server() {
    use kinora_db::NewDownload;
    let db = Database::open_in_memory().await.unwrap();
    let s = db
        .add_remote_server("Studio", "http://10.0.0.2:8686", "ada", "ref")
        .await
        .unwrap();
    let new = NewDownload {
        server_id: s.id,
        item_id: 42,
        title: "Heat",
        subtitle: Some("1995"),
        kind: "movie",
        poster: None,
        path: "downloads/1/42-Heat.mkv",
        max_height: None,
    };
    let d = db.add_download(&new).await.unwrap();
    assert_eq!((d.status.as_str(), d.received_bytes), ("queued", 0));
    assert!(db.add_download(&new).await.is_err(), "one copy per item");

    db.set_download_status(d.id, "downloading", None)
        .await
        .unwrap();
    db.set_download_progress(d.id, 500, Some(2000))
        .await
        .unwrap();
    db.set_download_progress(d.id, 900, None).await.unwrap();
    let d = db.get_download(d.id).await.unwrap();
    assert_eq!((d.received_bytes, d.size_bytes), (900, Some(2000)));
    assert!(
        db.download_at(&d.path).await.unwrap().is_none(),
        "not finished yet"
    );
    assert!(db.set_download_status(d.id, "bogus", None).await.is_err());
    db.set_download_fraction(d.id, 1.7, 1234).await.unwrap();
    let f = db.get_download(d.id).await.unwrap();
    assert_eq!((f.progress, f.received_bytes), (Some(1.0), 1234));

    assert_eq!(db.pause_interrupted_downloads().await.unwrap(), 1);
    assert_eq!(db.get_download(d.id).await.unwrap().status, "paused");
    db.set_download_status(d.id, "done", None).await.unwrap();
    let done = db.download_at(&d.path).await.unwrap().unwrap();
    assert!(done.completed_at.is_some());
    assert_eq!(db.downloads_of_server(s.id).await.unwrap().len(), 1);

    // Removing the server removes its downloads' rows.
    db.remove_remote_server(s.id).await.unwrap();
    assert!(db.list_downloads().await.unwrap().is_empty());
}
