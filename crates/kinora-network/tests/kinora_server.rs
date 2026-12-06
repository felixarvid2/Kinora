//! The desktop client against a real Kinora server started in this test:
//! sign-in, wrong passwords, browsing, images, progress and sign-out.

use std::sync::Arc;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement};
use kinora_network::kinora::normalize_url;
use kinora_network::{NetworkError, ServerClient};
use kinora_server::{AppState, auth};
use serde_json::json;

#[tokio::test]
async fn the_client_signs_in_browses_and_reports_progress() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(dir.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open(&paths.database()).await.unwrap();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    let file = media.join("Heat (1995).mkv");
    std::fs::write(&file, vec![7u8; 4096]).unwrap();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db
        .add_library_folder(lib, media.to_str().unwrap())
        .await
        .unwrap()
        .id;
    let file_id = db
        .upsert_file(&FileRecord {
            library_id: lib,
            folder_id: Some(folder),
            path: file.to_str().unwrap().into(),
            size_bytes: 4096,
            modified_at: 1,
            kind: "video".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let item = db
        .place_file(
            lib,
            file_id,
            &ItemPlacement::Movie {
                title: "Heat".into(),
                year: Some(1995),
            },
        )
        .await
        .unwrap();
    std::fs::create_dir_all(paths.artwork_cache()).unwrap();
    std::fs::write(
        paths.artwork_cache().join("1-poster.jpg"),
        b"\xff\xd8\xff poster",
    )
    .unwrap();
    sqlx::query("INSERT INTO artwork (item_id, kind, source, local_path, is_selected) VALUES (?, 'poster', 'local', 'cache/artwork/1-poster.jpg', 1)")
        .bind(item)
        .execute(db.pool())
        .await
        .unwrap();
    db.create_user("Ada", &auth::hash_password("ada password").unwrap(), false)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(kinora_server::serve(
        Arc::new(AppState::new(db.clone(), paths, 1)),
        listener,
        std::future::pending(),
    ));
    let base = normalize_url(&format!("{addr}/")).unwrap();
    assert_eq!(base, format!("http://{addr}"));

    let client = ServerClient::new();
    assert!(matches!(
        client.sign_in(&base, "Ada", "wrong password").await,
        Err(NetworkError::AuthFailed)
    ));
    let signed = client.sign_in(&base, "Ada", "ada password").await.unwrap();
    assert_eq!(signed.user_name, "Ada");
    assert!(!signed.is_admin);
    let token = signed.token;

    let libs = client.get(&base, &token, "/api/libraries").await.unwrap();
    assert_eq!(libs[0]["name"], "Films");
    assert!(
        libs[0].get("folders").is_none_or(|f| f.is_null()),
        "no paths for users"
    );
    let items = client
        .post(
            &base,
            &token,
            "/api/items/query",
            &json!({ "libraryId": lib }),
        )
        .await
        .unwrap();
    assert_eq!(items[0]["title"], "Heat");
    assert!(matches!(
        client.get(&base, &token, "/api/items/999999").await,
        Err(NetworkError::NotFound(_))
    ));

    let poster = dir.path().join("cache/remote/1/1-poster");
    assert!(
        client
            .download(
                &base,
                &token,
                &format!("/api/items/{item}/image/poster"),
                &poster
            )
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read(&poster).unwrap(), b"\xff\xd8\xff poster");
    assert!(
        !client
            .download(
                &base,
                &token,
                &format!("/api/items/{item}/image/backdrop"),
                &dir.path().join("b")
            )
            .await
            .unwrap()
    );

    // Progress lands on the server, for this account only.
    client
        .post(
            &base,
            &token,
            &format!("/api/items/{item}/progress"),
            &json!({ "positionMs": 61_000, "durationMs": 600_000, "finished": false }),
        )
        .await
        .unwrap();
    let detail = client
        .get(&base, &token, &format!("/api/items/{item}"))
        .await
        .unwrap();
    assert_eq!(detail["positionMs"], 61_000, "{detail}");
    let continuing = client
        .get(&base, &token, "/api/items/continue")
        .await
        .unwrap();
    assert_eq!(continuing[0]["id"], item);

    // Signed out: the token no longer works.
    client.sign_out(&base, &token).await;
    assert!(matches!(
        client.get(&base, &token, "/api/libraries").await,
        Err(NetworkError::AuthFailed)
    ));

    // Something that is not a Kinora server is refused before any
    // password is sent.
    let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other_addr = other.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut s, _)) = other.accept().await {
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).await.unwrap_or(0);
            assert!(!String::from_utf8_lossy(&buf[..n]).contains("password"));
            let _ = s
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
                .await;
        }
    });
    assert!(matches!(
        client
            .sign_in(&format!("http://{other_addr}"), "Ada", "ada password")
            .await,
        Err(NetworkError::Unreachable(_))
    ));
}
