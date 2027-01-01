//! The server over HTTP: sign-in, throttling, per-user state, admin rights,
//! paths hidden from users, images and direct play with ranges.

use std::sync::Arc;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement};
use kinora_server::{AppState, auth};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

mod ranges;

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
    let state = Arc::new(AppState::new(db.clone(), paths, 2));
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
    // The count covers every page of the same query.
    let count: Value = f
        .send(
            reqwest::Method::POST,
            &bea,
            "/api/items/count",
            json!({ "kinds": ["movie"], "limit": 1 }),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(count.as_u64(), Some(items.as_array().unwrap().len() as u64));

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
    // An administrator sees the whole path (`/…`, or `C:\…` on Windows).
    assert!(std::path::Path::new(detail["files"][0]["path"].as_str().unwrap()).is_absolute());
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

#[tokio::test]
async fn a_burst_of_guesses_gets_no_further_than_one_at_a_time() {
    let f = start().await;
    // 30 at once: more would meet the per-address connection limit.
    let guesses = (0..30).map(|i| {
        let http = f.http.clone();
        let url = format!("{}/api/auth/login", f.base);
        async move {
            http.post(url)
                .json(&json!({ "name": "Bea", "password": format!("guess {i}") }))
                .send()
                .await
                .unwrap()
                .status()
        }
    });
    let answers = futures_join_all(guesses).await;
    let wrong = answers
        .iter()
        .filter(|s| **s == StatusCode::UNAUTHORIZED)
        .count();
    assert!(
        wrong <= auth::MAX_FAILURES as usize,
        "{wrong} guesses were checked: {answers:?}"
    );
    assert!(
        answers.iter().all(|s| [
            StatusCode::UNAUTHORIZED,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::SERVICE_UNAVAILABLE
        ]
        .contains(s)),
        "{answers:?}"
    );
    // Once the failures are in, even the right password waits.
    while f.login("Bea", "guess again").await.status() == StatusCode::UNAUTHORIZED {}
    assert_eq!(
        f.login("Bea", "bea password").await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    // Over-long names are refused without work or a throttle entry.
    assert_eq!(
        f.login(&"x".repeat(5000), "whatever1").await.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn guessing_the_current_password_is_throttled() {
    let f = start().await;
    let token = f.token("Bea", "bea password").await;
    let mut statuses = Vec::new();
    for i in 0..auth::MAX_FAILURES + 1 {
        let r = f
            .send(
                reqwest::Method::POST,
                &token,
                "/api/me/password",
                json!({ "current": format!("guess {i}"), "new": "a new password" }),
            )
            .send()
            .await
            .unwrap();
        statuses.push(r.status());
    }
    assert_eq!(
        statuses.last(),
        Some(&StatusCode::TOO_MANY_REQUESTS),
        "{statuses:?}"
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|s| **s == StatusCode::BAD_REQUEST)
            .count(),
        auth::MAX_FAILURES as usize
    );
}

/// Run futures at once (avoids a dependency for one test).
async fn futures_join_all<F: std::future::Future + Send + 'static>(
    futures: impl IntoIterator<Item = F>,
) -> Vec<F::Output>
where
    F::Output: Send + 'static,
{
    let handles: Vec<_> = futures.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::new();
    for h in handles {
        out.push(h.await.unwrap());
    }
    out
}

#[tokio::test]
async fn idle_and_excess_connections_are_closed() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(dir.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open(&paths.database()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(AppState::new(db, paths, 1));
    tokio::spawn(kinora_server::serve_with(
        state,
        listener,
        std::future::pending(),
        kinora_server::Limits {
            header_timeout: std::time::Duration::from_secs(1),
            max_connections_per_address: 3,
            ..Default::default()
        },
    ));
    let ask = |host: &'static str| async move {
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(
            format!("GET /api/health HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
        let mut out = String::new();
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            s.read_to_string(&mut out),
        )
        .await;
        out
    };
    let health = || ask("127.0.0.1");
    assert!(health().await.starts_with("HTTP/1.1 200"));
    // A name a web page could point at the server (DNS rebinding).
    let rebound = ask("attacker.example.com:8686").await;
    assert!(rebound.starts_with("HTTP/1.1 421"), "{rebound}");
    assert!(
        rebound.contains("--allow-host attacker.example.com"),
        "{rebound}"
    );
    assert!(ask("nas.local").await.starts_with("HTTP/1.1 200"));

    // Three half-sent requests fill this address's share of connections.
    let mut idle = Vec::new();
    for _ in 0..3 {
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\n")
            .await
            .unwrap();
        idle.push(s);
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(health().await, "", "a fourth connection is closed at once");

    // Within the header timeout the slow ones are dropped, freeing room.
    let started = std::time::Instant::now();
    for s in &mut idle {
        let mut buf = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), s.read_to_end(&mut buf))
            .await
            .expect("the server closes a connection that sends no headers");
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(health().await.starts_with("HTTP/1.1 200"));

    // A kept-alive connection that goes quiet is closed too.
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), s.read_to_end(&mut buf))
        .await
        .expect("a silent connection is closed");
}

#[tokio::test]
async fn administrators_see_what_is_playing() {
    let f = start().await;
    let ada = f.token("Ada", "ada password").await;
    let bea = f.token("Bea", "bea password").await;
    let playing = |token: String| {
        let r = f.get(&token, "/api/playing");
        async move { r.send().await.unwrap() }
    };
    assert_eq!(
        playing(ada.clone()).await.json::<Value>().await.unwrap(),
        json!([])
    );
    let report = |finished: bool| {
        f.send(
            reqwest::Method::POST,
            &bea,
            &format!("/api/items/{}/progress", f.item),
            json!({ "positionMs": 61_000, "durationMs": 6_000_000, "finished": finished }),
        )
        .send()
    };
    assert_eq!(
        report(false).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    let list: Value = playing(ada.clone()).await.json().await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(
        (
            list[0]["user"].as_str(),
            list[0]["client"].as_str(),
            list[0]["title"].as_str(),
            list[0]["positionMs"].as_i64(),
            list[0]["transcoding"].as_bool()
        ),
        (
            Some("Bea"),
            Some("test"),
            Some("Heat"),
            Some(61_000),
            Some(false)
        )
    );
    assert_eq!(
        playing(bea.clone()).await.status(),
        StatusCode::FORBIDDEN,
        "only administrators see it"
    );
    // Finishing the item ends the entry.
    assert_eq!(report(true).await.unwrap().status(), StatusCode::NO_CONTENT);
    assert_eq!(playing(ada).await.json::<Value>().await.unwrap(), json!([]));
}

#[tokio::test]
async fn every_kind_of_range_on_a_local_file() {
    let f = start().await;
    let token = f.token("Bea", "bea password").await;
    let url = format!("{}/api/items/{}/stream", f.base, f.item);
    ranges::check(&f.http, &url, &token, &f.movie).await;
}

#[tokio::test]
async fn device_pairing_and_catalogue_sync_are_scoped_and_revocable() {
    use reqwest::Method;
    let f = start().await;
    let a = f.token("Ada", "ada password").await;
    let b = f.token("Bea", "bea password").await;
    let invite = || f.send(Method::POST, &a, "/api/me/invite", json!({}));
    let redeem = |body: Value| f.http.post(format!("{}/api/auth/pair", f.base)).json(&body);
    let code = invite()
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    f.send(Method::DELETE, &a, "/api/me/invite", json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        redeem(code).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let code = invite()
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let client = kinora_network::ServerClient::new();
    let paired = client
        .pair(&f.base, code["code"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(
        redeem(code).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let point = json!({"location":"kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/2","positionMs":1740000,"durationMs":2800000,"updatedAt":1000,"completed":false});
    let path = "/api/me/catalogue";
    let revision = |who: &str| f.get(who, "/api/me/catalogue/changes/0").send();
    let before = revision(&a).await.unwrap().json::<i64>().await.unwrap();
    let separate_before = revision(&b).await.unwrap().json::<i64>().await.unwrap();
    let sync = |token: &str, data: Value| f.send(Method::POST, token, path, data);
    assert_eq!(
        sync(&a, json!([point])).send().await.unwrap().status(),
        StatusCode::OK
    );
    let exchange = |who: &str, points: Value| {
        f.send(
            Method::POST,
            who,
            "/api/me/catalogue/exchange",
            json!({"points":points,"base":[]}),
        )
    };
    for (who, expected) in [(&paired.token, json!([point])), (&b, json!([]))] {
        assert_eq!(
            exchange(who, json!([]))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap(),
            expected
        );
    }
    let profile = |who: &str, entries: Value| {
        f.send(
            Method::POST,
            who,
            "/api/me/catalogue/profile",
            json!({
                "extended":true,"entries":entries,"progress":{"points":[],"base":[]}
            }),
        )
    };
    let entry =
        json!({"revision":1,"value":{"kind":"queue","location":point["location"],"rank":5}});
    assert_eq!(
        profile(&a, json!([entry])).send().await.unwrap().status(),
        StatusCode::OK
    );
    let received = profile(&paired.token, json!([]))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(received, json!({"points":[point],"entries":[entry]}));
    let separate = profile(&b, json!([]))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(separate, json!({"points":[],"entries":[]}));
    // A progress write and a profile write, without an echo from the peer.
    assert_eq!(
        revision(&paired.token)
            .await
            .unwrap()
            .json::<i64>()
            .await
            .unwrap(),
        before + 2
    );
    assert_eq!(
        revision(&b).await.unwrap().json::<i64>().await.unwrap(),
        separate_before
    );
    let mut invalid = entry.clone();
    invalid["value"]["path"] = json!("/home/never-send.mkv");
    assert_eq!(
        profile(&a, json!([invalid])).send().await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let mut stale = point.clone();
    stale["updatedAt"] = json!(900);
    stale["positionMs"] = json!(2300000);
    assert_eq!(
        sync(&paired.token, json!([stale]))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!([point])
    );
    assert_eq!(
        sync(&b, json!([]))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!([])
    );
    let mut bad = point.clone();
    bad["location"] = json!("https://example.org/media?token=private");
    assert_eq!(
        sync(&a, json!([bad])).send().await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let mut finished = point;
    finished["completed"] = json!(true);
    finished["positionMs"] = json!(0);
    assert_eq!(
        sync(&a, json!([finished]))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!([finished])
    );
    let list = f
        .get(&a, "/api/me/devices")
        .send()
        .await
        .unwrap()
        .json::<Vec<(i64, String, i64)>>()
        .await
        .unwrap();
    assert_eq!(list.len(), 1, "exclude own session and other users");
    let id = list
        .iter()
        .find(|row| row.1 == "Kinora paired device")
        .unwrap()
        .0;
    for (who, status) in [(&b, StatusCode::OK), (&a, StatusCode::UNAUTHORIZED)] {
        f.send(
            Method::DELETE,
            who,
            &format!("/api/me/devices/{id}"),
            json!({}),
        )
        .send()
        .await
        .unwrap();
        assert_eq!(
            exchange(&paired.token, json!([]))
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
        assert_eq!(
            f.get(&paired.token, "/api/me")
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
    }
}

#[tokio::test]
async fn stream_cast_requires_login_and_rejects_non_rd_links_and_disabled_swarms() {
    let f = start().await;
    let token = f.token("Ada", "ada password").await;
    let request =
        |owner: &str, source: Value| {
            f.send(reqwest::Method::POST,owner,"/api/cast/streams",json!({
        "target":{"receiver":"192.168.10.8","durationMs":3600000,"subtitle":2,"audio":1},
        "height":720,"positionMs":1740000,"language":"sv","source":source
    }))
        };
    let rd = json!({"kind":"rd","link":"https://127.0.0.1/d/never-open"});
    let torrent = json!({"kind":"torrent","torrent":{"hash":"bad","index":1,"info":"bad"}});
    assert_eq!(
        request("invalid", rd.clone())
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&token, rd.clone()).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let response = request(&token, rd)
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!response.text().await.unwrap().contains("never-open"));
    assert_eq!(
        request(&token, torrent).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let unexpected = json!({"kind":"rd","link":"https://127.0.0.1","token":"private"});
    assert_eq!(
        request(&token, unexpected).send().await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn admin_console_gates_operations_and_ends_old_sign_ins() {
    use reqwest::Method;
    // Include errors from the background snapshot task in a failed test.
    let _logs = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_test_writer()
            .finish(),
    );
    let f = start().await;
    let ui = f.http.get(format!("{}/", f.base)).send().await.unwrap();
    assert!(
        ui.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    assert!(ui.text().await.unwrap().contains("/web/app.js"));
    let admin = f.token("Ada", "ada password").await;
    let viewer = f.token("Bea", "bea password").await;
    for (method, path) in [
        (reqwest::Method::GET, "/api/admin/status"),
        (Method::PUT, "/api/admin/users/1/role"),
        (Method::DELETE, "/api/admin/sessions/1"),
        (Method::POST, "/api/admin/backups"),
        (Method::POST, "/api/admin/encoder"),
        (Method::DELETE, "/api/admin/cast/unknown"),
    ] {
        let r = f
            .send(method, &viewer, path, json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "{path}");
    }
    let status = || async {
        f.get(&admin, "/api/admin/status")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let report = status().await;
    assert!(report["metrics"]["sentBytes"].as_u64().unwrap() > 0);
    assert!(!report.to_string().contains(&admin) && !report.to_string().contains(&viewer));
    let devices = report["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let own = devices.iter().find(|d| d["current"] == true).unwrap();
    let other = devices.iter().find(|d| d["name"] == "Bea").unwrap();
    let role = |d: &Value| format!("/api/admin/users/{}/role", d["userId"]);
    let revoke = |d: &Value| {
        format!(
            "/api/admin/sessions/{}?userId={}&createdAt={}",
            d["id"], d["userId"], d["createdAt"]
        )
    };
    assert_eq!(
        f.send(Method::PUT, &admin, &role(own), json!({"isAdmin":false}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.send(Method::DELETE, &admin, &revoke(own), json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.send(Method::PUT, &admin, &role(other), json!({"isAdmin":true}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        f.get(&viewer, "/api/me").send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let new_token = f.token("Bea", "bea password").await;
    let latest = status().await;
    let bea = latest["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Bea")
        .unwrap();
    assert_eq!(
        f.send(Method::DELETE, &admin, &revoke(bea), json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.get(&new_token, "/api/admin/status")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        f.send(
            Method::POST,
            &admin,
            "/api/admin/encoder",
            json!({"encoder":"vaapi:/tmp/arbitrary","apply":true})
        )
        .send()
        .await
        .unwrap()
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.send(Method::POST, &admin, "/api/admin/backups", json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::ACCEPTED
    );
    for _ in 0..50 {
        let result = status().await;
        let backups = &result["backups"];
        assert_eq!(backups["failed"], false, "snapshot failed: {backups}");
        if backups["count"] == 1 && backups["running"] == false {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the backup did not finish");
}

#[tokio::test]
async fn web_player_scopes_range_access_to_the_file_and_login() {
    use reqwest::Method;
    let f = start().await;
    let owner = f.token("Ada", "ada password").await;
    let other = f.token("Bea", "bea password").await;
    let path = format!("/api/items/{}/web", f.item);
    let response = f
        .send(Method::POST, &owner, &path, json!({"audio":792}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let issue = || {
        f.send(Method::POST, &owner, &path, json!({}))
            .header("origin", "https://kinora.lan")
    };
    let r = issue().send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let set_cookie = r.headers()["set-cookie"].to_str().unwrap().to_owned();
    for flag in ["HttpOnly", "SameSite=Strict", "Secure"] {
        assert!(set_cookie.contains(flag))
    }
    let cookie = set_cookie.split(';').next().unwrap();
    let result = r.json::<Value>().await.unwrap();
    let id = result["play"].as_str().unwrap();
    let url = format!("{}/web-play/{id}/original", f.base);
    assert!(
        !result
            .to_string()
            .contains(cookie.split_once('=').unwrap().1)
    );
    assert!(!result.to_string().contains(&owner));
    assert!(set_cookie.contains(&format!("Path=/web-play/{id}/")));
    assert_eq!(
        f.http.get(&url).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let request = || {
        f.http
            .get(&url)
            .header("cookie", cookie)
            .header("range", "bytes=25-44")
    };
    assert_eq!(
        request()
            .header("sec-fetch-site", "cross-site")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let r = request().send().await.unwrap();
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert!(!r.headers().contains_key("access-control-allow-origin"));
    assert_eq!(r.headers()["cross-origin-resource-policy"], "same-origin");
    assert_eq!(r.bytes().await.unwrap(), &f.movie[25..45]);
    let close = format!("/api/web/{id}");
    let stop = |token: &str| f.send(Method::DELETE, token, &close, json!({}));
    assert_eq!(
        stop(&other).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request().send().await.unwrap().status(),
        StatusCode::PARTIAL_CONTENT
    );
    assert_eq!(
        stop(&owner).send().await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request().send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let r = issue().send().await.unwrap();
    let header = r.headers()["set-cookie"].to_str().unwrap().to_owned();
    let body = r.json::<Value>().await.unwrap();
    let url = format!(
        "{}/web-play/{}/original",
        f.base,
        body["play"].as_str().unwrap()
    );
    f.send(Method::POST, &owner, "/api/auth/logout", json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        f.http
            .get(url)
            .header("cookie", header.split(';').next().unwrap())
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn room_clock_only_accepts_current_host_and_in_order_updates() {
    use reqwest::Method;
    let f = start().await;
    let host = f.token("Ada", "ada password").await;
    let guest = f.token("Bea", "bea password").await;
    let room = |who: &str, data: Value| f.send(Method::POST, who, "/api/me/room", data);
    let init = json!({"action":"open","item":f.item,"positionMs":1740000,"playing":false,"rate":1});
    let leader = room(&host, init)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let code = leader["code"].as_str().unwrap();
    let tag = leader["tag"].as_str().unwrap();
    let view = json!({"action":"observe","tag":tag});
    assert_eq!(
        room(&guest, view.clone()).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let join = json!({"action":"join","code":code.to_lowercase()});
    let follower = room(&guest, join.clone())
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(follower["viewers"], 2);
    assert_eq!(follower["positionMs"], 1740000);
    assert!(follower["code"].is_null());
    let publish = |sequence, position| json!({"action":"tick","tag":tag,"sequence":sequence,"positionMs":position,"playing":false,"rate":1});
    assert_eq!(
        room(&guest, publish(1, 99)).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    for cmd in [publish(2, 4444), publish(1, 2222)] {
        let reply = room(&host, cmd)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(reply["positionMs"], 4444);
    }
    let leave = json!({"action":"leave","tag":tag});
    assert!(
        room(&guest, leave)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert_eq!(
        room(&guest, view.clone()).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert!(
        room(&guest, join.clone())
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    f.db.delete_session(&kinora_server::auth::token_hash(&host))
        .await
        .unwrap();
    for command in [view, join] {
        assert_eq!(
            room(&guest, command).send().await.unwrap().status(),
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn screen_transfer_is_private_single_use_and_bidirectional() {
    let f = start().await;
    let a = f.token("Ada", "ada password").await;
    let b = f.token("Ada", "ada password").await;
    let other = f.token("Bea", "bea password").await;
    let send =
        |token: &str, action| f.send(reqwest::Method::POST, token, "/api/me/handoff", action);
    let poll = |device| json!({"action":"poll","device":device,"catalogue":true,"available":true});
    let media = json!({"catalogue":"kinora-stream://v1/org.kinora.open-streams/series/tt1234567/2/3","edition":1,"durationMs":3600000,"positionMs":1740000,"paused":false,
       "audio":{"language":"sv","role":"main","dubbed":true,"forced":false,"sdh":false},"subtitle":{"language":"en","forced":false,"sdh":true},
       "audioDelayMs":0,"subtitleDelayMs":-150});
    let call = |token: &str, action| {
        let request = send(token, action);
        async move {
            request
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    call(&b, poll("linux")).await;
    for n in 0..41 {
        let (from, to, src, dst) = if n == 40 {
            (&a, &b, "android", "androidTv")
        } else if n % 2 == 0 {
            (&a, &b, "android", "linux")
        } else {
            (&b, &a, "linux", "android")
        };
        call(to, poll(dst)).await;
        let list = call(from, poll(src)).await;
        assert_eq!(list["screens"][0]["device"], dst);
        let offer = json!({"action":"offer","target":list["screens"][0]["ticket"],"media":media});
        if n == 0 {
            for field in ["url", "filename", "token", "catalogue"] {
                let mut invalid = offer.clone();
                invalid["media"][field] = json!("https://example.test/secret");
                assert!(
                    send(from, invalid)
                        .send()
                        .await
                        .unwrap()
                        .status()
                        .is_client_error()
                );
            }
        }
        let receipt = call(from, offer.clone()).await;
        let id = &receipt["id"];
        let step = |action| json!({"action":action,"id":id});
        assert_eq!(
            call(to, poll(dst)).await["incoming"]["media"]["catalogue"],
            media["catalogue"]
        );
        assert!(
            send(from, step("ready"))
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
        assert!(
            send(to, step("take"))
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
        if n == 0 {
            assert_eq!(call(&other, poll("linux")).await["screens"], json!([]));
            assert_eq!(
                send(&other, step("status")).send().await.unwrap().status(),
                StatusCode::NOT_FOUND
            );
        }
        call(to, step("ready")).await;
        let at = 1740256 + n;
        call(
            from,
            json!({"action":"commit","id":id,"positionMs":at,"paused":n%3==0}),
        )
        .await;
        let taken = call(to, step("take")).await;
        assert_eq!(taken["media"]["positionMs"], at);
        assert_eq!(taken["media"]["paused"], n % 3 == 0);
        assert_eq!(taken["media"]["audio"]["language"], "sv");
        assert_eq!(taken["media"]["subtitle"]["sdh"], true);
        assert!(
            send(from, step("cancel"))
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
        assert!(
            send(to, step("take"))
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
        call(to, step("finish")).await;
        assert_eq!(call(from, step("status")).await["phase"], "finished");
        assert!(
            send(from, offer)
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
    }
}
