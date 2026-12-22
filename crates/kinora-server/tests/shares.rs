//! Items whose files are on network shares: direct play with ranges and
//! HLS transcoding through the local stream proxy, against the Samba and
//! WebDAV test servers (`scripts/samba-test-server.sh`,
//! `scripts/webdav-test-server.sh`). Each part is skipped, with a message,
//! when its server's variables are not set.

use std::sync::Arc;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement, StreamRecord};
use kinora_network::{CredentialStore, MemoryStore, ShareAddr};
use kinora_server::{AppState, auth};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

mod ranges;

const FILM: &str = "Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv";

struct Share {
    kind: &'static str,
    uri: String,
    user: String,
    password: String,
}

fn share(var: &str, kind: &'static str) -> Option<Share> {
    let uri = std::env::var(var).ok()?;
    Some(Share {
        kind,
        uri: uri.trim_end_matches('/').to_string(),
        user: std::env::var(format!("{var}_USER")).ok()?,
        password: std::env::var(format!("{var}_PASSWORD")).ok()?,
    })
}

fn have(tool: &str) -> bool {
    std::process::Command::new(tool)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// A server whose library holds the share's film; returns (base URL,
/// token, item id, the file's address).
async fn serve(
    share: &Share,
    password_saved: &str,
) -> (String, String, i64, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(dir.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open(&paths.database()).await.unwrap();
    let store = Arc::new(MemoryStore::default());
    store.set("share-pw", password_saved).unwrap();
    db.add_network_source(
        "Test share",
        share.kind,
        &share.uri,
        Some(&share.user),
        Some("share-pw"),
    )
    .await
    .unwrap();
    let file = ShareAddr::parse(&share.uri)
        .unwrap()
        .join(FILM)
        .unwrap()
        .uri();
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db
        .add_library_folder(lib, &format!("{}/Movies", share.uri))
        .await
        .unwrap()
        .id;
    let file_id = db
        .upsert_file(&FileRecord {
            library_id: lib,
            folder_id: Some(folder),
            path: file.clone(),
            size_bytes: 1,
            modified_at: 1,
            kind: "video".into(),
            streams: vec![
                StreamRecord {
                    stream_index: 0,
                    kind: "video".into(),
                    codec: Some("h264".into()),
                    height: Some(720),
                    ..Default::default()
                },
                StreamRecord {
                    stream_index: 1,
                    kind: "audio".into(),
                    codec: Some("aac".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
        .await
        .unwrap();
    let item = db
        .place_file(
            lib,
            file_id,
            &ItemPlacement::Movie {
                title: "Harbour Lights".into(),
                year: Some(2019),
            },
        )
        .await
        .unwrap();
    db.create_user("Ada", &auth::hash_password("ada password").unwrap(), false)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = AppState::new(db, paths, 2).with_credentials(store);
    tokio::spawn(kinora_server::serve(
        Arc::new(state),
        listener,
        std::future::pending(),
    ));
    let http = Client::builder().no_proxy().build().unwrap();
    let login: Value = http
        .post(format!("{base}/api/auth/login"))
        .json(&json!({ "name": "Ada", "password": "ada password" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    (
        base,
        login["token"].as_str().unwrap().to_string(),
        item,
        file,
        dir,
    )
}

async fn check(share: Share) {
    let http = Client::builder().no_proxy().build().unwrap();
    let (base, token, item, _file, dir) = serve(&share, &share.password).await;
    let stream = format!("{base}/api/items/{item}/stream");

    // The whole file, then a range of it.
    let full = http.get(&stream).bearer_auth(&token).send().await.unwrap();
    assert_eq!(full.status(), StatusCode::OK, "{}", share.kind);
    assert_eq!(full.headers()["accept-ranges"], "bytes");
    let full = full.bytes().await.unwrap();
    assert!(full.len() > 10_000, "{} bytes", full.len());
    let part = http
        .get(&stream)
        .bearer_auth(&token)
        .header("range", "bytes=1000-1999")
        .send()
        .await
        .unwrap();
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers()["content-range"],
        format!("bytes 1000-1999/{}", full.len()).as_str()
    );
    assert_eq!(part.bytes().await.unwrap(), full.slice(1000..2000));
    ranges::check(&http, &stream, &token, &full).await;
    let local = dir.path().join("film.mkv");
    std::fs::write(&local, &full).unwrap();
    let probe = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=format_name",
            "-of",
            "csv=p=0",
        ])
        .arg(&local)
        .output()
        .await
        .unwrap();
    assert!(
        String::from_utf8_lossy(&probe.stdout).contains("matroska"),
        "the streamed file is the film"
    );
    // No token, no file.
    assert_eq!(
        http.get(&stream).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    // HLS from the share: scaled down by ffmpeg reading the proxy.
    let r = http
        .post(format!("{base}/api/items/{item}/transcode"))
        .bearer_auth(&token)
        .json(&json!({ "maxHeight": 144 }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::OK,
        "{}",
        r.text().await.unwrap_or_default()
    );
    let hls: Value = r.json().await.unwrap();
    let playlist = hls["playlist"].as_str().unwrap();
    let out = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-headers",
            &format!("Authorization: Bearer {token}\r\n"),
        ])
        .args([
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=height",
            "-of",
            "csv=p=0",
        ])
        .arg(format!("{base}{playlist}"))
        .env("no_proxy", "*")
        .output()
        .await
        .unwrap();
    // One line per HLS program, all the same stream.
    let heights: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    assert!(
        !heights.is_empty() && heights.iter().all(|h| h == "144"),
        "{heights:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // A wrong saved password is reported, not hidden.
    let (base, token, item, _, _dir) = serve(&share, "wrong password").await;
    let r = http
        .get(format!("{base}/api/items/{item}/stream"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::BAD_GATEWAY, "{}", share.kind);
    let body: Value = r.json().await.unwrap();
    assert!(
        body["error"].as_str().unwrap_or("").contains("refused"),
        "{body}"
    );
}

#[tokio::test]
async fn files_on_shares_stream_and_transcode() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipped: ffmpeg and ffprobe are needed");
        return;
    }
    let mut ran = false;
    match share("KINORA_TEST_SMB", "smb") {
        Some(s) => {
            check(s).await;
            ran = true;
        }
        None => {
            eprintln!("skipped SMB: KINORA_TEST_SMB is not set (see scripts/samba-test-server.sh)")
        }
    }
    match share("KINORA_TEST_DAV", "webdav") {
        Some(s) => {
            check(s).await;
            ran = true;
        }
        None => eprintln!(
            "skipped WebDAV: KINORA_TEST_DAV is not set (see scripts/webdav-test-server.sh)"
        ),
    }
    if !ran {
        eprintln!("skipped: no test share");
    }
}
