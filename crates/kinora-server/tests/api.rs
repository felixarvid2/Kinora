//! The server over HTTP: sign-in, throttling, per-user state, admin rights,
//! paths hidden from users, images and direct play with ranges.

use std::sync::Arc;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement};
use kinora_server::{AppState, auth};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

struct Fixture {
    base: String,
    http: Client,
    item: i64,
    movie: Vec<u8>,
    db: Database,
    _dir: tempfile::TempDir,
}

async fn start() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(dir.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open(&paths.database()).await.unwrap();

    // A movie file, and a poster in the artwork cache.
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    let movie: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let file_path = media.join("Heat (1995).mkv");
    std::fs::write(&file_path, &movie).unwrap();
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
    let file = db
        .upsert_file(&FileRecord {
            library_id: lib,
            folder_id: Some(folder),
            path: file_path.to_str().unwrap().into(),
            size_bytes: movie.len() as i64,
            modified_at: 1,
            kind: "video".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let item = db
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

    db.create_user("Ada", &auth::hash_password("ada password").unwrap(), true)
        .await
        .unwrap();
    db.create_user("Bea", &auth::hash_password("bea password").unwrap(), false)
        .await
        .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(AppState {
        db: db.clone(),
        paths,
        throttle: Default::default(),
    });
    tokio::spawn(kinora_server::serve(
        state,
        listener,
        std::future::pending(),
    ));
    Fixture {
        base,
        http: Client::builder().no_proxy().build().unwrap(),
        item,
        movie,
        db,
        _dir: dir,
    }
}

impl Fixture {
    async fn login(&self, name: &str, password: &str) -> reqwest::Response {
        self.http
            .post(format!("{}/api/auth/login", self.base))
            .json(&json!({ "name": name, "password": password, "client": "test" }))
            .send()
            .await
            .unwrap()
    }

    async fn token(&self, name: &str, password: &str) -> String {
        let r = self.login(name, password).await;
        assert_eq!(r.status(), StatusCode::OK);
        r.json::<Value>().await.unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn get(&self, token: &str, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}{path}", self.base))
            .bearer_auth(token)
    }

    fn send(
        &self,
        method: reqwest::Method,
        token: &str,
        path: &str,
        body: Value,
    ) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token)
            .json(&body)
    }
}

#[tokio::test]
async fn sign_in_sessions_and_throttling() {
    let f = start().await;
    let health = f
        .http
        .get(format!("{}/api/health", f.base))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    assert_eq!(health.headers()["x-content-type-options"], "nosniff");

    // Nothing else without a token, or with a bad one.
    let r = f
        .http
        .get(format!("{}/api/libraries", f.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(r.headers()["www-authenticate"], "Bearer");
    assert_eq!(
        f.get("nonsense", "/api/libraries")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let r = f
        .http
        .get(format!("{}/api/libraries?token=x", f.base))
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::UNAUTHORIZED,
        "tokens are not read from URLs"
    );

    // Unknown names and wrong passwords get the same answer.
    let unknown = f.login("Nobody", "whatever1").await;
    let wrong = f.login("Ada", "wrong password").await;
    assert_eq!(
        (unknown.status(), wrong.status()),
        (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED)
    );
    assert_eq!(
        unknown.json::<Value>().await.unwrap(),
        wrong.json::<Value>().await.unwrap()
    );
    assert_eq!(
        f.login("local", "").await.status(),
        StatusCode::UNAUTHORIZED,
        "the local user cannot sign in"
    );

    let token = f.token("ada", "ada password").await;
    let me: Value = f
        .get(&token, "/api/me")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (me["name"].as_str(), me["isAdmin"].as_bool()),
        (Some("Ada"), Some(true))
    );
    assert!(me.get("passwordHash").is_none());
    // Only the hash of the token is stored.
    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM sessions")
        .fetch_one(f.db.pool())
        .await
        .unwrap();
    assert_eq!(stored, auth::token_hash(&token));

    let out = f
        .send(reqwest::Method::POST, &token, "/api/auth/logout", json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(out.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        f.get(&token, "/api/me").send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // After five failures in a row the name is refused for a while, even
    // with the right password.
    for _ in 0..auth::MAX_FAILURES {
        assert_eq!(
            f.login("Bea", "guess guess").await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let blocked = f.login("Bea", "bea password").await;
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        blocked.headers()["retry-after"]
            .to_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );
}

#[tokio::test]
async fn browsing_streaming_and_per_user_state() {
    let f = start().await;
    let ada = f.token("Ada", "ada password").await;
    let bea = f.token("Bea", "bea password").await;

    // Libraries: folders for administrators only.
    let libs: Value = f
        .get(&ada, "/api/libraries")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(libs[0]["folders"][0].as_str().unwrap().ends_with("media"));
    let libs: Value = f
        .get(&bea, "/api/libraries")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(libs[0]["name"], "Films");
    assert!(libs[0].get("folders").is_none());

    let items: Value = f
        .send(
            reqwest::Method::POST,
            &bea,
            "/api/items/query",
            json!({ "kinds": ["movie"] }),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(items[0]["title"], "Heat");

    // The detail shows a file name, not the server's path, to users.
    let detail: Value = f
        .get(&bea, &format!("/api/items/{}", f.item))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(detail["files"][0]["path"], "Heat (1995).mkv");
    let detail: Value = f
        .get(&ada, &format!("/api/items/{}", f.item))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        detail["files"][0]["path"]
            .as_str()
            .unwrap()
            .starts_with('/')
    );
    assert_eq!(
        f.get(&bea, "/api/items/999999")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    // Direct play with ranges.
    let whole = f
        .get(&bea, &format!("/api/items/{}/stream", f.item))
        .send()
        .await
        .unwrap();
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(whole.bytes().await.unwrap().as_ref(), f.movie.as_slice());
    let part = f
        .get(&bea, &format!("/api/items/{}/stream", f.item))
        .header("Range", "bytes=1000-1999")
        .send()
        .await
        .unwrap();
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers()["content-range"],
        format!("bytes 1000-1999/{}", f.movie.len())
    );
    assert_eq!(part.bytes().await.unwrap().as_ref(), &f.movie[1000..2000]);
    let anon = f
        .http
        .get(format!("{}/api/items/{}/stream", f.base, f.item))
        .send()
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);

    let poster = f
        .get(&bea, &format!("/api/items/{}/image/poster", f.item))
        .send()
        .await
        .unwrap();
    assert_eq!(poster.status(), StatusCode::OK);
    assert!(poster.bytes().await.unwrap().ends_with(b"poster"));
    assert_eq!(
        f.get(&bea, &format!("/api/items/{}/image/backdrop", f.item))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    // An image path pointing outside the cache is not served.
    sqlx::query("UPDATE artwork SET local_path = 'library.db'")
        .execute(f.db.pool())
        .await
        .unwrap();
    assert_eq!(
        f.get(&bea, &format!("/api/items/{}/image/poster", f.item))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    // Progress and watched state are per user.
    let r = f
        .send(
            reqwest::Method::POST,
            &bea,
            &format!("/api/items/{}/progress", f.item),
            json!({ "positionMs": 30_000, "durationMs": 600_000 }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let continuing = |token: String| {
        let req = f.get(&token, "/api/items/continue");
        async move { req.send().await.unwrap().json::<Value>().await.unwrap() }
    };
    let hers = continuing(bea.clone()).await;
    assert_eq!(
        (hers[0]["title"].as_str(), hers[0]["positionMs"].as_i64()),
        (Some("Heat"), Some(30_000))
    );
    assert_eq!(continuing(ada.clone()).await, json!([]));
    let r = f
        .send(
            reqwest::Method::PUT,
            &ada,
            &format!("/api/items/{}/watched", f.item),
            json!({ "value": true }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let watched = |token: String| {
        let req = f.get(&token, &format!("/api/items/{}", f.item));
        async move { req.send().await.unwrap().json::<Value>().await.unwrap()["watched"].as_bool() }
    };
    assert_eq!(
        (watched(ada.clone()).await, watched(bea.clone()).await),
        (Some(true), Some(false))
    );
    // Finishing clears the resume point and marks the item watched.
    f.send(
        reqwest::Method::POST,
        &bea,
        &format!("/api/items/{}/progress", f.item),
        json!({ "positionMs": 600_000, "finished": true }),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(continuing(bea.clone()).await, json!([]));
    assert_eq!(watched(bea.clone()).await, Some(true));
    // The desktop app's own (local) user is untouched.
    assert!(!f.db.item_summary(f.item).await.unwrap().watched);
}

#[tokio::test]
async fn accounts_need_an_administrator() {
    let f = start().await;
    let ada = f.token("Ada", "ada password").await;
    let bea = f.token("Bea", "bea password").await;
    assert_eq!(
        f.get(&bea, "/api/users").send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let r = f
        .send(
            reqwest::Method::POST,
            &bea,
            "/api/users",
            json!({ "name": "Cid", "password": "cid password", "isAdmin": true }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);

    let short = f
        .send(
            reqwest::Method::POST,
            &ada,
            "/api/users",
            json!({ "name": "Cid", "password": "short" }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(short.status(), StatusCode::BAD_REQUEST);
    let created = f
        .send(
            reqwest::Method::POST,
            &ada,
            "/api/users",
            json!({ "name": "Cid", "password": "cid password" }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let cid: Value = created.json().await.unwrap();
    assert_eq!(cid["isAdmin"], false);
    let users: Value = f
        .get(&ada, "/api/users")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(users.as_array().unwrap().len(), 4, "local, Ada, Bea, Cid");
    let cid_token = f.token("cid", "cid password").await;

    let me: Value = f
        .get(&ada, "/api/me")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let r = f
        .send(
            reqwest::Method::DELETE,
            &ada,
            &format!("/api/users/{}", me["id"]),
            json!({}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::BAD_REQUEST,
        "an administrator cannot delete themselves"
    );
    let r = f
        .send(
            reqwest::Method::DELETE,
            &ada,
            &format!("/api/users/{}", cid["id"]),
            json!({}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        f.get(&cid_token, "/api/me").send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // Changing one's password needs the current one and ends all sessions.
    let r = f
        .send(
            reqwest::Method::POST,
            &bea,
            "/api/me/password",
            json!({ "current": "nope nope", "new": "new bea password" }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    let r = f
        .send(
            reqwest::Method::POST,
            &bea,
            "/api/me/password",
            json!({ "current": "bea password", "new": "new bea password" }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        f.get(&bea, "/api/me").send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        f.login("Bea", "bea password").await.status(),
        StatusCode::UNAUTHORIZED
    );
    f.token("Bea", "new bea password").await;

    // Oversized bodies are refused.
    let big = "x".repeat(100 * 1024);
    let r = f
        .send(
            reqwest::Method::POST,
            &ada,
            "/api/items/query",
            json!({ "search": big }),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);
}
