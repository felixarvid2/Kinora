use super::*;
use crate::{PositionUpdate, StreamReplay};

const SERIES: &str = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
const KEY: &str = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1";
fn queued(rank: Option<i64>) -> ProfileValue {
    ProfileValue::Queue {
        location: SERIES.into(),
        rank,
    }
}

async fn sync(
    db: &Database,
    login: &RemoteServer,
    server: &Database,
    decision: Option<&CatalogueDecision>,
) -> CatalogueResult {
    let batch = db.profile_batch(login, decision, true).await.unwrap();
    let json = serde_json::to_string(&batch).unwrap();
    for secret in [
        "local-file-name",
        "private-token",
        "https:",
        "poster.jpg",
        "/home/",
    ] {
        assert!(!json.contains(secret));
    }
    let incoming = serde_json::from_str(&json).unwrap();
    let response = server.exchange_profile(&incoming).await.unwrap();
    db.accept_profile(login, &batch, &response, decision)
        .await
        .unwrap()
}

async fn position(db: &Database, position_ms: i64) {
    db.save_position_with_source(
        &PositionUpdate {
            location: KEY,
            position_ms,
            duration_ms: Some(3600000),
            ..Default::default()
        },
        Some(&StreamReplay::Torrent {
            hash: "a".repeat(40),
            filename: "local-file-name.mkv".into(),
        }),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn two_offline_devices_choose_once_then_reopen_with_the_same_profile() {
    let dir = tempfile::tempdir().unwrap();
    let ap = dir.path().join("phone.db");
    let bp = dir.path().join("laptop.db");
    let a = Database::open(&ap).await.unwrap();
    let b = Database::open(&bp).await.unwrap();
    let server = Database::open_in_memory().await.unwrap();
    let other = server
        .create_user("Second", "test hash", false)
        .await
        .unwrap();
    let second = server.for_user(other.id);
    second
        .save_profile_values(&[queued(Some(99))])
        .await
        .unwrap();
    let left = a
        .add_remote_server("TV", "https://home.test", "Ada", "private-token")
        .await
        .unwrap();
    let right = b
        .add_remote_server("TV", "https://home.test", "Ada", "private-token")
        .await
        .unwrap();
    a.remember_stream_catalogue(&crate::StreamCatalogueEntry {
        item: crate::StreamTitle {
            location: SERIES.into(),
            title: "Night sky".into(),
            year: Some(2026),
            poster: Some("https://home.test/poster.jpg".into()),
        },
        episodes: vec![(1, 1), (1, 2), (1, 3)],
    })
    .await
    .unwrap();
    position(&a, 720000).await;
    a.save_profile_values(&[queued(Some(1))]).await.unwrap();
    sync(&a, &left, &server, None).await;
    sync(&b, &right, &server, None).await;
    let basic = server
        .exchange_profile(&ProfileBatch {
            progress: Default::default(),
            extended: false,
            entries: vec![],
        })
        .await
        .unwrap();
    assert!(basic.entries.is_empty());

    position(&a, 1410000).await;
    position(&b, 1740000).await;
    a.save_profile_values(&[
        queued(Some(2)),
        ProfileValue::Languages {
            audio: vec!["en".into()],
            subtitles: vec!["sv".into()],
            auto_select: true,
        },
    ])
    .await
    .unwrap();
    b.save_profile_values(&[ProfileValue::Subtitle {
        location: SERIES.into(),
        choice: Some(ProfileTrack {
            language: "sv".into(),
            forced: false,
            sdh: true,
            role: None,
        }),
    }])
    .await
    .unwrap();
    assert!(sync(&a, &left, &server, None).await.conflicts.is_empty());
    let mut result = sync(&b, &right, &server, None).await;
    assert_eq!(result.conflicts.len(), 1);
    let conflict = result.conflicts.pop().unwrap();
    assert_eq!(
        (conflict.remote.position_ms, conflict.local.position_ms),
        (1410000, 1740000)
    );
    let choice = CatalogueDecision {
        conflict,
        keep_local: true,
    };
    assert!(
        sync(&b, &right, &server, Some(&choice))
            .await
            .conflicts
            .is_empty()
    );
    assert!(sync(&a, &left, &server, None).await.conflicts.is_empty());
    a.close().await;
    b.close().await;
    let a = Database::open(&ap).await.unwrap();
    let b = Database::open(&bp).await.unwrap();
    for (device, login) in [(&a, &left), (&b, &right)] {
        let result = sync(device, login, &server, None).await;
        assert!(result.conflicts.is_empty());
        assert_eq!(result.changed, 0);
        assert_eq!(
            device.get_position(KEY).await.unwrap().unwrap().position_ms,
            1740000
        );
        assert!(
            device
                .profile_subtitle(KEY)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .sdh
        );
        assert_eq!(
            device.profile_entries().await.unwrap(),
            server.profile_entries().await.unwrap()
        );
        assert_eq!(
            device.stream_activity().await.unwrap().catalogue[0].episodes,
            vec![(1, 1), (1, 2), (1, 3)]
        );
    }

    // A reply already in flight must not undo an explicit decision.
    let old = b.profile_batch(&right, None, true).await.unwrap();
    let stale = server.exchange_profile(&old).await.unwrap();
    a.set_stream_watched(SERIES, &[(1, 1)], true).await.unwrap();
    a.save_profile_values(&[queued(None)]).await.unwrap();
    sync(&a, &left, &server, None).await;
    server.exchange_profile(&old).await.unwrap();
    position(&b, 1810000).await;
    assert!(sync(&b, &right, &server, None).await.conflicts.is_empty());
    for device in [&a, &b] {
        let progress = device.stream_progress(SERIES).await.unwrap();
        assert!(progress[0].watched);
        assert_eq!(progress[0].position_ms, 0);
        assert_eq!(
            device.stream_activity().await.unwrap().catalogue[0].episodes[1],
            (1, 2)
        );
        assert!(
            device
                .profile_entries()
                .await
                .unwrap()
                .iter()
                .any(|e| e.value == queued(None))
        );
    }
    b.set_stream_watched(SERIES, &[(1, 1)], false)
        .await
        .unwrap();
    b.accept_profile(&right, &old, &stale, None).await.unwrap();
    sync(&b, &right, &server, None).await;
    server.exchange_profile(&old).await.unwrap();
    sync(&a, &left, &server, None).await;
    for device in [&a, &b, &server] {
        assert!(device.stream_progress(SERIES).await.unwrap().is_empty());
        let points = device.catalogue_points().await.unwrap();
        assert!(!points[0].completed);
        assert_eq!(points[0].position_ms, 0);
    }
    assert!(second.catalogue_points().await.unwrap().is_empty());
    assert_eq!(
        second.profile_entries().await.unwrap(),
        vec![ProfileEntry {
            revision: 1,
            value: queued(Some(99))
        }]
    );
}

#[tokio::test]
async fn upgrade_v25_and_restore_both_backup_generations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let old = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    // v2.5.0 includes migrations 1–22, unchanged since that tag.
    crate::MIGRATOR.run_to(22, &old).await.unwrap();
    let old_db = Database {
        pool: old,
        user_id: crate::LOCAL_USER_ID,
        cache_bytes: Default::default(),
    };
    // Seed v22 using its original columns.
    sqlx::query("INSERT INTO playback_positions(user_id,location,position_ms,duration_ms,stream_replay,updated_at)
        VALUES (?, ?, 1740000, 3600000, ?, ?)")
        .bind(old_db.user_id).bind(KEY)
        .bind(serde_json::to_string(&StreamReplay::Torrent { hash: "a".repeat(40), filename: "local-file-name.mkv".into() }).unwrap())
        .bind(crate::now()).execute(&old_db.pool).await.unwrap();
    let old_backup = dir.path().join("old.db");
    old_db.backup_to(&old_backup).await.unwrap();
    old_db.close().await;
    let db = Database::open(&path).await.unwrap();
    assert_eq!(
        db.get_position(KEY).await.unwrap().unwrap().position_ms,
        1740000
    );
    db.save_profile_values(&[queued(Some(2))]).await.unwrap();
    let fresh = dir.path().join("fresh.db");
    db.backup_to(&fresh).await.unwrap();
    db.close().await;
    for (backup, expected) in [(&old_backup, 0), (&fresh, 1)] {
        Database::stage_restore(backup, &path).await.unwrap();
        Database::apply_pending_restore(&path, &dir.path().join(format!("keep-{expected}")))
            .await
            .unwrap()
            .unwrap();
        let db = Database::open(&path).await.unwrap();
        assert_eq!(
            db.get_position(KEY).await.unwrap().unwrap().position_ms,
            1740000
        );
        assert!(db.stream_replay(KEY).await.unwrap().is_some());
        assert_eq!(db.profile_entries().await.unwrap().len(), expected);
        db.close().await;
    }
}

#[tokio::test]
async fn first_sync_of_an_offline_rewatch_keeps_both_the_tick_and_progress() {
    let phone = Database::open_in_memory().await.unwrap();
    let server = Database::open_in_memory().await.unwrap();
    let paired = Database::open_in_memory().await.unwrap();
    let login = phone
        .add_remote_server("TV", "https://home.test", "Ada", "phone")
        .await
        .unwrap();
    let other = paired
        .add_remote_server("TV", "https://home.test", "Ada", "other")
        .await
        .unwrap();
    phone
        .set_stream_watched(SERIES, &[(1, 1)], true)
        .await
        .unwrap();
    position(&phone, 120000).await;
    assert!(
        sync(&phone, &login, &server, None)
            .await
            .conflicts
            .is_empty()
    );
    assert!(
        sync(&paired, &other, &server, None)
            .await
            .conflicts
            .is_empty()
    );
    for db in [&phone, &server, &paired] {
        let watched = db.stream_progress(SERIES).await.unwrap();
        assert_eq!(watched.len(), 1);
        assert!(watched[0].watched);
        assert_eq!(watched[0].position_ms, 120000);
    }
    assert_eq!(sync(&paired, &other, &server, None).await.changed, 0);
}

#[tokio::test]
async fn queue_preserves_punctuation_in_catalogue_titles() {
    let db = Database::open_in_memory().await.unwrap();
    let guide = ProfileValue::Guide {
        location: SERIES.into(),
        title: "What If…? #3 · 100%".into(),
        year: Some(2021),
        episodes: vec![(1, 1)],
    };
    db.save_profile_values(&[queued(Some(1)), guide.clone()])
        .await
        .unwrap();
    let entries = db.profile_entries().await.unwrap();
    assert!(entries.iter().any(|entry| entry.value == guide));
}

#[tokio::test]
async fn rejects_transport_secrets_and_rolls_back_invalid_batches() {
    let db = Database::open_in_memory().await.unwrap();
    assert!(
        serde_json::from_value::<ProfileValue>(serde_json::json!({
            "kind":"queue","location":KEY,"rank":1,"apiKey":"private-token"
        }))
        .is_err()
    );
    for path in [
        "https://example.test/private",
        "magnet:?xt=urn:btih:example",
        "title?key=example",
        "/home/user/test",
        "C:\\Films\\test",
        "0123456789ABCDEF0123456789ABCDEF",
    ] {
        let guide = ProfileValue::Guide {
            location: SERIES.into(),
            title: path.into(),
            year: None,
            episodes: vec![],
        };
        assert!(
            db.save_profile_values(&[queued(Some(4)), guide])
                .await
                .is_err()
        );
        assert!(db.profile_entries().await.unwrap().is_empty());
    }
    assert!(
        db.save_profile_values(&[ProfileValue::Queue {
            location: "https://other.invalid".into(),
            rank: None
        }])
        .await
        .is_err()
    );
    assert!(
        db.save_profile_values(&[ProfileValue::Languages {
            audio: vec!["/tmp/path".into()],
            subtitles: vec![],
            auto_select: false
        }])
        .await
        .is_err()
    );
}
