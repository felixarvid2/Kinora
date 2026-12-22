//! The matcher end to end against a local HTTP server that serves recorded
//! (TVmaze, MusicBrainz) and schema-conformant (TMDB) responses.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement, ItemQuery};
use kinora_metadata::http::Http;
use kinora_metadata::musicbrainz::MusicBrainz;
use kinora_metadata::tmdb::Tmdb;
use kinora_metadata::tvmaze::Tvmaze;
use kinora_metadata::{
    LookupKind, MAX_CREDITS, MAX_GENRES, MAX_TEXT, MatchOutcome, Matcher, MetadataError,
    ProviderConfig,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{name}")).unwrap()
}

type Request = (String, HashMap<String, String>);

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<Request>>>);

/// One answer of the mock server: status, an optional `Retry-After` header
/// and the body.
type Answer = (u16, Option<&'static str>, Vec<u8>);

/// `Answer` with the header kept as text, ready to write.
type Reply = (u16, Option<String>, Vec<u8>);

/// A minimal HTTP/1.1 server: exact path → (status, body). Each body may
/// contain `{BASE}`, replaced by the server's own address, and recorded
/// TVmaze image URLs are rewritten to point at the server.
async fn serve(routes: Vec<(&str, u16, Vec<u8>)>) -> (String, Log) {
    let routes = routes
        .into_iter()
        .map(|(p, s, b)| (p, vec![(s, None, b)]))
        .collect();
    serve_all(routes).await
}

/// Like [`serve`], but a path may answer with several answers in turn (the
/// last one repeats), so a service can rate-limit or fail a request first.
async fn serve_all(routes: Vec<(&str, Vec<Answer>)>) -> (String, Log) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: HashMap<String, Vec<Reply>> = routes
        .into_iter()
        .map(|(p, answers)| {
            let answers = answers
                .into_iter()
                .map(|(s, header, b)| {
                    let text = String::from_utf8(b.clone())
                        .map(|t| {
                            t.replace("{BASE}", &base)
                                .replace("https://static.tvmaze.com", &base)
                                .into_bytes()
                        })
                        .unwrap_or(b);
                    (s, header.map(str::to_string), text)
                })
                .collect();
            (p.to_string(), answers)
        })
        .collect();
    let routes = Arc::new(routes);
    let seen = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
    let log = Log::default();
    let log2 = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            let seen = seen.clone();
            let log = log2.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&buf).to_string();
                let mut lines = head.lines();
                let target = lines
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                let headers: HashMap<String, String> = lines
                    .filter_map(|l| l.split_once(": "))
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                    .collect();
                log.0.lock().unwrap().push((target.clone(), headers));
                let path = target.split('?').next().unwrap_or("/");
                let (status, retry_after, body) = {
                    let mut seen = seen.lock().unwrap();
                    let n = seen.entry(path.to_string()).or_insert(0);
                    let answer = routes.get(path).filter(|a| !a.is_empty()).map(|a| {
                        let answer = a[(*n).min(a.len() - 1)].clone();
                        *n += 1;
                        answer
                    });
                    answer.unwrap_or((404, None, b"{}".to_vec()))
                };
                let ctype = if body.starts_with(&[0xFF, 0xD8]) {
                    "image/jpeg"
                } else {
                    "application/json"
                };
                let retry = match retry_after {
                    Some(s) => format!("Retry-After: {s}\r\n"),
                    None => String::new(),
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n{retry}Connection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });
    (base, log)
}

async fn setup(kind: LibraryKind) -> (Database, AppPaths, tempfile::TempDir, i64, i64) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(tmp.path());
    paths.ensure().unwrap();
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("L", kind).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/media").await.unwrap().id;
    (db, paths, tmp, lib, folder)
}

async fn add(db: &Database, lib: i64, folder: i64, path: &str, placement: ItemPlacement) -> i64 {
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
    db.place_file(lib, f, &placement).await.unwrap()
}

fn fast_http(db: &Database) -> Http {
    let mut http = Http::new(Some(db.clone())).unwrap();
    for p in ["tvmaze", "tmdb", "musicbrainz", "coverartarchive"] {
        http = http.with_interval(p, Duration::ZERO);
    }
    http
}

fn episode(show: &str, s: i32, e: i32) -> ItemPlacement {
    ItemPlacement::Episode {
        show: show.into(),
        show_year: None,
        season: s,
        episode: e,
        episode_end: None,
        title: None,
    }
}

#[tokio::test]
async fn tv_show_from_tvmaze_without_a_key() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Tv).await;
    let e1 = add(
        &db,
        lib,
        folder,
        "/media/Northern.Lights.S01E01.mkv",
        episode("Northern Lights", 1, 1),
    )
    .await;
    let e2 = add(
        &db,
        lib,
        folder,
        "/media/Northern.Lights.S01E02.mkv",
        episode("Northern Lights", 1, 2),
    )
    .await;
    let show = db.item_detail(e1).await.unwrap().ancestors[0].id;

    let (base, log) = serve(vec![
        (
            "/search/shows",
            200,
            fixture("tvmaze-search-northern-lights.json"),
        ),
        ("/shows/33046", 200, fixture("tvmaze-show-33046.json")),
        (
            "/uploads/images/original_untouched/133/333650.jpg",
            200,
            fixture("poster.jpg"),
        ),
        (
            "/uploads/images/original_untouched/133/333870.jpg",
            200,
            fixture("poster.jpg"),
        ),
    ])
    .await;
    let mut m = Matcher::new(db.clone(), paths.clone(), ProviderConfig::default()).unwrap();
    m.http = fast_http(&db);
    m.tvmaze = Tvmaze::new(&base);

    let report = m
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert_eq!(
        (report.matched, report.no_match, report.errors.len()),
        (1, 0, 0),
        "{report:?}"
    );

    let d = db.item_detail(show).await.unwrap();
    assert_eq!(d.summary.title, "Northern Lights");
    assert_eq!(d.summary.year, Some(2006));
    assert_eq!(d.match_status, "matched");
    assert_eq!(d.genres, ["Comedy", "Drama"], "stored sorted by name");
    assert!(
        d.external_ids
            .iter()
            .any(|x| x.provider == "tvmaze" && x.external_id == "33046")
    );
    assert!(
        d.external_ids
            .iter()
            .any(|x| x.provider == "imdb" && x.external_id == "tt0497863")
    );
    assert!(
        d.credits
            .iter()
            .any(|c| c.name == "Robson Green" && c.character.as_deref() == Some("Colin"))
    );
    assert_eq!(
        db.item_detail(e1).await.unwrap().summary.title,
        "The Holiday"
    );
    assert_eq!(
        db.item_detail(e2).await.unwrap().summary.title,
        "The Driver"
    );
    let season = db.item_detail(e1).await.unwrap().ancestors[1].id;
    assert!(
        db.item_detail(season)
            .await
            .unwrap()
            .summary
            .poster
            .is_some(),
        "season poster"
    );

    // Second run: nothing pending, and responses come from the cache.
    let requests = log.0.lock().unwrap().len();
    m.match_item(&db.match_target(show).await.unwrap())
        .await
        .unwrap();
    let log_now: Vec<String> = log
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|(t, _)| t.clone())
        .collect();
    assert_eq!(
        log_now.len(),
        requests,
        "cached responses were fetched again: {log_now:?}"
    );
    assert!(
        m.match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
            .await
            .unwrap()
            .matched
            == 0
    );
}

#[tokio::test]
async fn movie_from_tmdb_with_v3_key_and_artwork() {
    let (db, paths, tmp, lib, folder) = setup(LibraryKind::Movies).await;
    let movie = add(
        &db,
        lib,
        folder,
        "/media/Arrival.2016.mkv",
        ItemPlacement::Movie {
            title: "Arrival".into(),
            year: Some(2016),
        },
    )
    .await;
    let (base, log) = serve(vec![
        (
            "/3/search/movie",
            200,
            fixture("tmdb-search-movie-arrival.json"),
        ),
        ("/3/movie/329865", 200, fixture("tmdb-movie-329865.json")),
        ("/img/w780/poster-arrival.jpg", 200, fixture("poster.jpg")),
        (
            "/img/w1280/backdrop-arrival.jpg",
            200,
            fixture("poster.jpg"),
        ),
    ])
    .await;
    let config = ProviderConfig {
        tmdb_api_key: Some("secret-v3-key".into()),
        language: "sv-SE".into(),
        enabled: vec![],
    };
    let mut m = Matcher::new(db.clone(), paths.clone(), config).unwrap();
    m.http = fast_http(&db);
    m.tmdb = Some(
        Tmdb::with_base(&format!("{base}/3"), "secret-v3-key", "sv-SE")
            .with_image_base(&format!("{base}/img")),
    );

    let outcome = m
        .match_item(&db.match_target(movie).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(&outcome, MatchOutcome::Matched { id, .. } if id == "329865"),
        "{outcome:?}"
    );
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.tagline.as_deref(), Some("Why are they here?"));
    assert_eq!(
        d.content_rating.as_deref(),
        Some("11"),
        "Swedish certification for sv-SE"
    );
    assert_eq!(d.genres, ["Drama", "Mystery", "Science Fiction"]);
    assert_eq!(d.credits[0].name, "Denis Villeneuve");
    let poster = d.summary.poster.expect("poster stored");
    assert!(poster.starts_with("cache/artwork/"), "{poster}");
    assert!(tmp.path().join(&poster).is_file());
    assert!(d.summary.backdrop.is_some());

    // The key goes to TMDB but never into the cache or anywhere else.
    assert!(
        log.0
            .lock()
            .unwrap()
            .iter()
            .any(|(t, _)| t.contains("api_key=secret-v3-key"))
    );
    let leaked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM metadata_cache WHERE request_key LIKE '%secret%' OR response LIKE '%secret%'")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(leaked, 0);
}

#[tokio::test]
async fn tmdb_v4_token_is_sent_as_bearer_and_shows_get_episodes() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Tv).await;
    let e1 = add(
        &db,
        lib,
        folder,
        "/media/Harbour.Watch.S01E01.mkv",
        episode("Harbour Watch", 1, 1),
    )
    .await;
    let (base, log) = serve(vec![
        (
            "/3/search/tv",
            200,
            fixture("tmdb-search-tv-harbour-watch.json"),
        ),
        ("/3/tv/90001", 200, fixture("tmdb-tv-90001.json")),
        (
            "/3/tv/90001/season/1",
            200,
            fixture("tmdb-tv-90001-season-1.json"),
        ),
        ("/img/w780/still-hw-101.jpg", 200, fixture("poster.jpg")),
    ])
    .await;
    let token = "eyJhbGciOiJIUzI1NiJ9.test.token";
    let config = ProviderConfig {
        tmdb_api_key: Some(token.into()),
        language: "en-US".into(),
        enabled: vec![],
    };
    let mut m = Matcher::new(db.clone(), paths, config).unwrap();
    m.http = fast_http(&db);
    m.tmdb = Some(
        Tmdb::with_base(&format!("{base}/3"), token, "en-US")
            .with_image_base(&format!("{base}/img")),
    );
    let show = db.item_detail(e1).await.unwrap().ancestors[0].id;
    m.match_item(&db.match_target(show).await.unwrap())
        .await
        .unwrap();

    let ep = db.item_detail(e1).await.unwrap();
    assert_eq!(ep.summary.title, "Low Water");
    assert_eq!(
        ep.summary.overview.as_deref(),
        Some("A body washes ashore.")
    );
    assert!(
        ep.summary.poster.is_some(),
        "episode still stored as thumbnail"
    );
    let s = db.item_detail(show).await.unwrap();
    assert_eq!(s.content_rating.as_deref(), Some("TV-14"));
    assert_eq!(s.credits[0].role, "creator");
    for (target, headers) in log
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, _)| t.starts_with("/3/"))
    {
        assert!(!target.contains("api_key"), "{target}");
        assert_eq!(
            headers.get("authorization").map(String::as_str),
            Some(&*format!("Bearer {token}"))
        );
    }
}

#[tokio::test]
async fn album_from_musicbrainz_with_cover() {
    let (db, paths, tmp, lib, folder) = setup(LibraryKind::Music).await;
    let track = add(
        &db,
        lib,
        folder,
        "/media/Radiohead/OK Computer/01 Airbag.flac",
        ItemPlacement::Track {
            artist: "Radiohead".into(),
            album: "OK Computer".into(),
            year: None,
            disc: None,
            track: Some(1),
            title: "Airbag".into(),
            genre: None,
        },
    )
    .await;
    let album = db.item_detail(track).await.unwrap().ancestors[1].id;
    let (base, _log) = serve(vec![
        (
            "/ws/2/release-group",
            200,
            fixture("mb-search-ok-computer.json"),
        ),
        (
            "/ws/2/release-group/b1392450-e666-3926-a536-22c65f834433",
            200,
            fixture("mb-release-group-ok-computer.json"),
        ),
        (
            "/release-group/b1392450-e666-3926-a536-22c65f834433/front-500",
            200,
            fixture("poster.jpg"),
        ),
    ])
    .await;
    let mut m = Matcher::new(db.clone(), paths, ProviderConfig::default()).unwrap();
    m.http = fast_http(&db);
    m.musicbrainz = MusicBrainz::new(&format!("{base}/ws/2"), &base);
    let outcome = m
        .match_item(&db.match_target(album).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(outcome, MatchOutcome::Matched { .. }),
        "{outcome:?}"
    );
    let d = db.item_detail(album).await.unwrap();
    assert_eq!(d.summary.year, Some(1997));
    assert!(
        d.genres.contains(&"Alternative Rock".to_string()),
        "{:?}",
        d.genres
    );
    let cover = d.summary.poster.expect("cover stored");
    assert!(tmp.path().join(cover).is_file());
}

#[tokio::test]
async fn no_match_is_recorded_and_offline_stops_without_marking() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Tv).await;
    add(
        &db,
        lib,
        folder,
        "/media/Zzqx.S01E01.mkv",
        episode("Zzqx Nonexistent Show", 1, 1),
    )
    .await;

    // Search returns nothing → the item is marked failed and not retried.
    let (base, _) = serve(vec![("/search/shows", 200, b"[]".to_vec())]).await;
    let mut m = Matcher::new(db.clone(), paths.clone(), ProviderConfig::default()).unwrap();
    m.http = fast_http(&db);
    m.tvmaze = Tvmaze::new(&base);
    let r = m
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert_eq!(r.no_match, 1);
    assert!(db.match_targets(lib, false).await.unwrap().is_empty());
    let cached: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM metadata_cache")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(cached, 0, "an empty search result must not be cached");

    // Unreachable service → the run stops and the item stays pending for a retry.
    let mut m = Matcher::new(db.clone(), paths, ProviderConfig::default()).unwrap();
    m.http = fast_http(&db);
    m.tvmaze = Tvmaze::new("http://127.0.0.1:9");
    let r = m
        .match_library(lib, true, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert!(r.stopped.is_some(), "{r:?}");
    assert_eq!(db.match_targets(lib, true).await.unwrap().len(), 1);
}

#[tokio::test]
async fn movies_without_a_tmdb_key_are_skipped_not_failed() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Movies).await;
    let movie = add(
        &db,
        lib,
        folder,
        "/media/Heat.1995.mkv",
        ItemPlacement::Movie {
            title: "Heat".into(),
            year: Some(1995),
        },
    )
    .await;
    let m = Matcher::new(db.clone(), paths, ProviderConfig::default()).unwrap();
    assert!(m.provider_for(LookupKind::Movie).is_none());
    let outcome = m
        .match_item(&db.match_target(movie).await.unwrap())
        .await
        .unwrap();
    assert!(matches!(outcome, MatchOutcome::Skipped { .. }));
    // Still pending, so adding a key later matches it.
    assert_eq!(db.match_targets(lib, false).await.unwrap().len(), 1);
    let items = db.list_items(&ItemQuery::default()).await.unwrap();
    assert_eq!(items[0].title, "Heat");
}

/// Real services. Run with `cargo test -p kinora-metadata -- --ignored`.
#[tokio::test]
#[ignore = "talks to the real TVmaze and MusicBrainz APIs"]
async fn live_tvmaze_and_musicbrainz() {
    let (db, paths, _tmp, _lib, _folder) = setup(LibraryKind::Tv).await;
    let m = Matcher::new(db, paths, ProviderConfig::default()).unwrap();
    let shows = m
        .search(LookupKind::Show, "Northern Lights", Some(2006), None)
        .await
        .unwrap();
    assert_eq!(shows[0].id, "33046", "{shows:?}");
    // TVmaze answers a lookup with a redirect to the show.
    let looked_up = m.tvmaze.lookup(&m.http, "imdb", "tt0497863").await.unwrap();
    assert_eq!(looked_up.as_deref(), Some("33046"));
    let albums = m
        .search(LookupKind::Album, "OK Computer", None, Some("Radiohead"))
        .await
        .unwrap();
    assert_eq!(
        albums[0].id, "b1392450-e666-3926-a536-22c65f834433",
        "{albums:?}"
    );
    let details = m
        .details("musicbrainz", LookupKind::Album, &albums[0].id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(details.meta.year, Some(1997));
}

#[tokio::test]
async fn fix_match_is_kept_and_refresh_fetches_again() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Tv).await;
    let e1 = add(
        &db,
        lib,
        folder,
        "/media/NL.S01E01.mkv",
        episode("NL", 1, 1),
    )
    .await;
    let show = db.item_detail(e1).await.unwrap().ancestors[0].id;
    let (base, log) = serve(vec![(
        "/shows/33046",
        200,
        fixture("tvmaze-show-33046.json"),
    )])
    .await;
    let mut m = Matcher::new(db.clone(), paths, ProviderConfig::default()).unwrap();
    m.http = fast_http(&db);
    m.tvmaze = Tvmaze::new(&base);

    // An earlier match elsewhere (a plugin, say) is replaced, not kept
    // beside the new one, or a refresh would go back to it.
    db.apply_metadata(
        show,
        &kinora_db::ItemMetadata {
            external_ids: vec![("plugin:org.example.films".into(), "7".into())],
            ..Default::default()
        },
        true,
    )
    .await
    .unwrap();

    // "NL" would never match automatically; the user picks the show.
    m.apply_candidate(show, "tvmaze", "33046").await.unwrap();
    assert_eq!(
        db.external_id(show, "plugin:org.example.films")
            .await
            .unwrap(),
        None
    );
    let d = db.item_detail(show).await.unwrap();
    assert_eq!(
        (d.summary.title.as_str(), d.match_status.as_str()),
        ("Northern Lights", "manual")
    );
    assert_eq!(
        db.item_detail(e1).await.unwrap().summary.title,
        "The Holiday"
    );
    // Automatic runs leave a user's choice alone…
    assert!(db.match_targets(lib, true).await.unwrap().is_empty());
    // …and the next scan still files "NL" episodes under the renamed show.
    let e2 = add(
        &db,
        lib,
        folder,
        "/media/NL.S01E02.mkv",
        episode("NL", 1, 2),
    )
    .await;
    assert_eq!(db.item_detail(e2).await.unwrap().ancestors[0].id, show);

    // Refresh asks the provider again instead of reading the cache.
    let api_calls = || {
        log.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| t.starts_with("/shows/"))
            .count()
    };
    let before = api_calls();
    let outcome = m.refresh_item(show).await.unwrap();
    assert!(
        matches!(outcome, MatchOutcome::Matched { ref id, .. } if id == "33046"),
        "{outcome:?}"
    );
    assert_eq!(api_calls(), before + 1);
    assert_eq!(db.item_detail(show).await.unwrap().match_status, "manual");
}

/// An IMDb id from an NFO goes through TMDB's /find and TVmaze's lookup
/// instead of a title search, and NFO fields stay as the NFO wrote them.
#[tokio::test]
async fn ids_from_nfo_files_skip_the_title_search() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Movies).await;
    // A file name no search would find.
    let movie = add(
        &db,
        lib,
        folder,
        "/media/arv-final-cut.mkv",
        ItemPlacement::Movie {
            title: "arv final cut".into(),
            year: None,
        },
    )
    .await;
    let nfo = kinora_db::ItemMetadata {
        overview: Some("From the NFO".into()),
        external_ids: vec![("imdb".into(), "tt2543164".into())],
        ..Default::default()
    };
    db.apply_local_metadata(movie, &nfo, "1-1").await.unwrap();

    let (base, log) = serve(vec![
        (
            "/3/find/tt2543164",
            200,
            br#"{"movie_results":[{"id":329865,"title":"Arrival"}],"tv_results":[]}"#.to_vec(),
        ),
        ("/3/movie/329865", 200, fixture("tmdb-movie-329865.json")),
        ("/img/w780/poster-arrival.jpg", 200, fixture("poster.jpg")),
        (
            "/img/w1280/backdrop-arrival.jpg",
            200,
            fixture("poster.jpg"),
        ),
        ("/lookup/shows", 200, br#"{"id":33046}"#.to_vec()),
        ("/shows/33046", 200, fixture("tvmaze-show-33046.json")),
    ])
    .await;
    let config = ProviderConfig {
        tmdb_api_key: Some("k".into()),
        language: "en-US".into(),
        enabled: vec![],
    };
    let mut m = Matcher::new(db.clone(), paths.clone(), config).unwrap();
    m.http = fast_http(&db);
    m.tmdb = Some(
        Tmdb::with_base(&format!("{base}/3"), "k", "en-US").with_image_base(&format!("{base}/img")),
    );
    m.tvmaze = Tvmaze::new(&base);

    let outcome = m
        .match_item(&db.match_target(movie).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(&outcome, MatchOutcome::Matched { id, .. } if id == "329865"),
        "{outcome:?}"
    );
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.summary.title, "Arrival", "the NFO gave no title");
    assert_eq!(d.summary.overview.as_deref(), Some("From the NFO"));
    assert_eq!(d.tagline.as_deref(), Some("Why are they here?"));
    assert_eq!(d.match_status, "matched");

    // A show with a TVDB id from tvshow.nfo, matched through TVmaze (used
    // for shows when there is no TMDB key).
    m.tmdb = None;
    let tv = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let tv_folder = db.add_library_folder(tv, "/tv").await.unwrap().id;
    let ep = add(&db, tv, tv_folder, "/tv/NL/S01E01.mkv", episode("NL", 1, 1)).await;
    let show = db.item_detail(ep).await.unwrap().ancestors[0].id;
    let nfo = kinora_db::ItemMetadata {
        external_ids: vec![("tvdb".into(), "79348".into())],
        ..Default::default()
    };
    db.apply_local_metadata(show, &nfo, "1-1").await.unwrap();
    let outcome = m
        .match_item(&db.match_target(show).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(&outcome, MatchOutcome::Matched { id, .. } if id == "33046"),
        "{outcome:?}"
    );
    assert_eq!(
        db.item_detail(show).await.unwrap().summary.title,
        "Northern Lights"
    );

    let targets: Vec<String> = log
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|(t, _)| t.clone())
        .collect();
    assert!(
        !targets.iter().any(|t| t.contains("/search")),
        "searched although the id was known: {targets:?}"
    );
    assert!(
        targets
            .iter()
            .any(|t| t.starts_with("/3/find/tt2543164?") && t.contains("external_source=imdb_id"))
    );
    assert!(targets.iter().any(|t| t == "/lookup/shows?thetvdb=79348"));
}

/// The artwork picker: candidates from TVmaze for a show and a season, a
/// choice that refreshes keep, URLs from elsewhere refused, and a reset.
#[tokio::test]
async fn artwork_picker_lists_chooses_and_resets() {
    let (db, paths, tmp, lib, folder) = setup(LibraryKind::Tv).await;
    let e1 = add(
        &db,
        lib,
        folder,
        "/media/Northern.Lights.S01E01.mkv",
        episode("Northern Lights", 1, 1),
    )
    .await;
    let show = db.item_detail(e1).await.unwrap().ancestors[0].id;
    let season = db.item_detail(e1).await.unwrap().ancestors[1].id;
    let (base, _log) = serve(vec![
        (
            "/search/shows",
            200,
            fixture("tvmaze-search-northern-lights.json"),
        ),
        ("/shows/33046", 200, fixture("tvmaze-show-33046.json")),
        (
            "/shows/33046/images",
            200,
            fixture("tvmaze-show-33046-images.json"),
        ),
        (
            "/shows/33046/seasons",
            200,
            fixture("tvmaze-show-33046-seasons.json"),
        ),
        (
            "/uploads/images/original_untouched/133/333650.jpg",
            200,
            fixture("poster.jpg"),
        ),
        (
            "/uploads/images/original_untouched/133/333870.jpg",
            200,
            fixture("poster.jpg"),
        ),
    ])
    .await;
    let mut m = Matcher::new(db.clone(), paths.clone(), ProviderConfig::default()).unwrap();
    m.http = fast_http(&db);
    m.tvmaze = Tvmaze::new(&base);
    m.match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    let automatic = db.selected_artwork(show, "poster").await.unwrap().unwrap();
    assert_eq!(automatic.source, "tvmaze");

    let candidates = m.artwork_candidates(show).await.unwrap();
    // The recorded show has one poster and a banner, which is skipped.
    assert_eq!(candidates.len(), 1, "{candidates:?}");
    assert_eq!(candidates[0].kind, "poster");
    assert_eq!(
        candidates[0].url,
        format!("{base}/uploads/images/original_untouched/133/333650.jpg")
    );
    assert_eq!(candidates[0].width, Some(1040));
    assert_eq!(
        automatic.remote_url.as_deref(),
        Some(candidates[0].url.as_str())
    );
    let season_candidates = m.artwork_candidates(season).await.unwrap();
    assert_eq!(season_candidates.len(), 1);
    assert!(season_candidates[0].url.ends_with("/333870.jpg"));

    // Choosing the season's image as the show poster is refused: it was
    // not offered for the show. So is any other URL.
    assert!(
        m.choose_artwork(show, "poster", &season_candidates[0].url)
            .await
            .is_err()
    );
    assert!(
        m.choose_artwork(show, "poster", "http://127.0.0.1:1/x.jpg")
            .await
            .is_err()
    );

    let path = m
        .choose_artwork(show, "poster", &candidates[0].url)
        .await
        .unwrap();
    assert!(path.contains("-user-"), "{path}");
    assert!(tmp.path().join(&path).is_file());
    let chosen = db.selected_artwork(show, "poster").await.unwrap().unwrap();
    assert_eq!(chosen.source, "user");

    // A refresh keeps the user's choice.
    m.refresh_item(show).await.unwrap();
    assert_eq!(
        db.selected_artwork(show, "poster")
            .await
            .unwrap()
            .unwrap()
            .source,
        "user"
    );

    // An image file from disk replaces it, and the earlier choice's file goes.
    let own = tmp.path().join("mine.jpg");
    std::fs::write(&own, fixture("poster.jpg")).unwrap();
    let from_file = m.artwork_from_file(show, "poster", &own).await.unwrap();
    assert!(
        !tmp.path().join(&path).exists(),
        "replaced choice left on disk"
    );
    assert!(tmp.path().join(&from_file).is_file());
    let not_image = tmp.path().join("notes.txt");
    std::fs::write(&not_image, "hello").unwrap();
    assert!(
        m.artwork_from_file(show, "poster", &not_image)
            .await
            .is_err()
    );

    // Reset: the automatic image is back and the user's file is gone.
    m.reset_artwork(show, "poster").await.unwrap();
    let back = db.selected_artwork(show, "poster").await.unwrap().unwrap();
    assert_eq!(back.source, "tvmaze");
    assert_eq!(back.local_path, automatic.local_path);
    assert!(!tmp.path().join(&from_file).exists());
}

/// Stands in for the app's plugins.
struct FakeExtras {
    asked: Mutex<Vec<String>>,
}

impl kinora_metadata::ExtraProviders for FakeExtras {
    fn search<'a>(
        &'a self,
        kind: LookupKind,
        title: &'a str,
        _year: Option<i64>,
    ) -> kinora_metadata::BoxFuture<'a, Vec<kinora_metadata::Candidate>> {
        self.asked.lock().unwrap().push(title.to_string());
        let found = |id: &str, title: &str, year| kinora_metadata::Candidate {
            provider: "plugin:org.example.films".into(),
            id: id.into(),
            kind,
            title: title.into(),
            year: Some(year),
            overview: None,
            image_url: None,
            subtitle: None,
            provider_score: None,
            country: None,
        };
        let out = match title {
            "Heat" => vec![found("2", "Heat Wave", 2001), found("1", "Heat", 1995)],
            _ => vec![found("3", "Something else", 1950)],
        };
        Box::pin(async move { out })
    }

    fn details<'a>(
        &'a self,
        provider: &'a str,
        id: &'a str,
    ) -> kinora_metadata::BoxFuture<
        'a,
        Option<(
            kinora_metadata::Details,
            Option<kinora_metadata::FetchedImage>,
        )>,
    > {
        let d = kinora_metadata::Details {
            provider: provider.into(),
            id: id.into(),
            meta: kinora_db::ItemMetadata {
                title: Some("Heat".into()),
                year: Some(1995),
                overview: Some("From a plugin.".into()),
                external_ids: vec![(provider.into(), id.into())],
                ..Default::default()
            },
            poster_url: None,
            backdrop_url: None,
            children: Vec::new(),
        };
        let png = b"\x89PNG\r\n\x1a\nnot really".to_vec();
        Box::pin(async move { Some((d, Some(("https://img.example.org/heat.png".into(), png)))) })
    }
}

#[tokio::test]
async fn extra_providers_match_what_the_built_in_one_cannot() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Movies).await;
    let heat = add(
        &db,
        lib,
        folder,
        "/media/Heat.1995.mkv",
        ItemPlacement::Movie {
            title: "Heat".into(),
            year: Some(1995),
        },
    )
    .await;
    let other = add(
        &db,
        lib,
        folder,
        "/media/Ronin.1998.mkv",
        ItemPlacement::Movie {
            title: "Ronin".into(),
            year: Some(1998),
        },
    )
    .await;
    let extras = Arc::new(FakeExtras {
        asked: Mutex::new(Vec::new()),
    });
    // No TMDB key: only the extra provider can match films.
    let m = Matcher::new(db.clone(), paths.clone(), ProviderConfig::default())
        .unwrap()
        .with_extras(extras.clone());

    let outcome = m
        .match_item(&db.match_target(heat).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(&outcome, MatchOutcome::Matched { provider, id, .. }
            if provider == "plugin:org.example.films" && id == "1"),
        "the best-scoring candidate, not the first: {outcome:?}"
    );
    let d = db.item_detail(heat).await.unwrap();
    assert_eq!(d.summary.overview.as_deref(), Some("From a plugin."));
    assert_eq!(
        db.external_id(heat, "plugin:org.example.films")
            .await
            .unwrap()
            .as_deref(),
        Some("1")
    );
    let poster = db.selected_artwork(heat, "poster").await.unwrap().unwrap();
    assert_eq!(poster.source, "plugin:org.example.films");
    assert!(paths.root().join(poster.local_path.unwrap()).is_file());

    // A candidate that does not score well enough is not applied, and the
    // item stays pending, as without the extra provider.
    let outcome = m
        .match_item(&db.match_target(other).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(outcome, MatchOutcome::Skipped { .. }),
        "{outcome:?}"
    );
    assert_eq!(db.item_detail(other).await.unwrap().summary.title, "Ronin");
    assert_eq!(db.match_targets(lib, false).await.unwrap().len(), 1);
    // Refreshing goes through the same path.
    let outcome = m.refresh_item(other).await.unwrap();
    assert!(
        matches!(outcome, MatchOutcome::Skipped { .. }),
        "{outcome:?}"
    );
    assert_eq!(*extras.asked.lock().unwrap(), ["Heat", "Ronin", "Ronin"]);
}

/// A well-formed but hostile TMDB movie answer: 10 000 cast members, 10 000
/// crew entries, 10 000 genres, and text a megabyte long.
fn hostile_movie_answer() -> Vec<u8> {
    let cast: Vec<serde_json::Value> = (0..10_000)
        .map(|i| {
            serde_json::json!({
                "id": i,
                "name": format!("Actor {i}"),
                "character": "c".repeat(1_000),
            })
        })
        .collect();
    let crew: Vec<serde_json::Value> = (0..10_000)
        .map(|i| serde_json::json!({"id": i, "name": format!("Crew {i}"), "job": "Director"}))
        .collect();
    let genres: Vec<serde_json::Value> = (0..10_000)
        .map(|i| serde_json::json!({"id": i, "name": format!("Genre {i}")}))
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "id": 329865,
        "title": "Arrival",
        "release_date": "2016-11-10",
        "overview": "o".repeat(1 << 20),
        "tagline": "t".repeat(1 << 20),
        "genres": genres,
        "credits": {"cast": cast, "crew": crew},
    }))
    .unwrap()
}

fn tmdb_matcher(db: &Database, paths: &AppPaths, base: &str) -> Matcher {
    let config = ProviderConfig {
        tmdb_api_key: Some("secret-v3-key".into()),
        language: "en-US".into(),
        enabled: vec![],
    };
    let mut m = Matcher::new(db.clone(), paths.clone(), config).unwrap();
    // Without the response cache each answer comes from the server, so one
    // hostile answer does not hide the next.
    let mut http = Http::new(None).unwrap();
    for p in ["tvmaze", "tmdb", "musicbrainz", "coverartarchive"] {
        http = http.with_interval(p, Duration::ZERO);
    }
    m.http = http;
    m.tmdb = Some(
        Tmdb::with_base(&format!("{base}/3"), "secret-v3-key", "en-US")
            .with_image_base(&format!("{base}/img")),
    );
    m
}

#[tokio::test]
async fn hostile_answers_do_not_panic_and_are_capped() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Movies).await;
    let movie = add(
        &db,
        lib,
        folder,
        "/media/Arrival.2016.mkv",
        ItemPlacement::Movie {
            title: "Arrival".into(),
            year: Some(2016),
        },
    )
    .await;
    let (base, _) = serve(vec![
        (
            "/3/search/movie",
            200,
            fixture("tmdb-search-movie-arrival.json"),
        ),
        ("/3/movie/329865", 200, hostile_movie_answer()),
    ])
    .await;
    let m = tmdb_matcher(&db, &paths, &base);

    let outcome = m
        .match_item(&db.match_target(movie).await.unwrap())
        .await
        .unwrap();
    assert!(
        matches!(&outcome, MatchOutcome::Matched { id, .. } if id == "329865"),
        "{outcome:?}"
    );
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.match_status, "matched");
    assert_eq!(d.credits.len(), MAX_CREDITS);
    assert_eq!(d.genres.len(), MAX_GENRES);
    assert_eq!(
        d.summary.overview.as_deref().unwrap().chars().count(),
        MAX_TEXT
    );
    assert_eq!(d.tagline.as_deref().unwrap().chars().count(), MAX_TEXT);
    assert!(d.credits.iter().all(|c| c.name.chars().count() <= MAX_TEXT));
}

#[tokio::test]
async fn an_answer_that_cannot_be_read_leaves_the_item_unmatched() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Movies).await;
    let movie = add(
        &db,
        lib,
        folder,
        "/media/Arrival.2016.mkv",
        ItemPlacement::Movie {
            title: "Arrival".into(),
            year: Some(2016),
        },
    )
    .await;
    // An earlier run found nothing and marked it failed.
    db.mark_match_attempt(movie, "failed").await.unwrap();
    assert_eq!(db.item_detail(movie).await.unwrap().match_status, "failed");

    // Malformed JSON: an error, but the item is left unmatched so the next
    // run tries it again.
    let (base, _) = serve(vec![("/3/search/movie", 200, b"{not json".to_vec())]).await;
    let m = tmdb_matcher(&db, &paths, &base);
    let e = m.match_item(&db.match_target(movie).await.unwrap()).await;
    assert!(matches!(e, Err(MetadataError::Parse(_))), "{e:?}");
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.match_status, "unmatched");
    assert_eq!(d.summary.title, "Arrival", "nothing was applied");
    assert_eq!(
        db.match_targets(lib, false).await.unwrap().len(),
        1,
        "the next automatic run tries it again"
    );

    // An error status, through a full run: recorded as an error, not as
    // "no match found".
    let (base, _) = serve(vec![("/3/search/movie", 500, b"{}".to_vec())]).await;
    let m = tmdb_matcher(&db, &paths, &base);
    let r = m
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert_eq!((r.no_match, r.errors.len()), (0, 1), "{r:?}");
    assert_eq!(
        db.item_detail(movie).await.unwrap().match_status,
        "unmatched"
    );

    // A result list of the wrong type is unreadable, not an empty search.
    let (base, _) = serve(vec![(
        "/3/search/movie",
        200,
        br#"{"results": "Arrival"}"#.to_vec(),
    )])
    .await;
    let m = tmdb_matcher(&db, &paths, &base);
    let e = m.match_item(&db.match_target(movie).await.unwrap()).await;
    assert!(matches!(e, Err(MetadataError::Parse(_))), "{e:?}");
    assert_eq!(
        db.item_detail(movie).await.unwrap().match_status,
        "unmatched"
    );

    // Details that cannot be read leave it unmatched too.
    let (base, _) = serve(vec![
        (
            "/3/search/movie",
            200,
            fixture("tmdb-search-movie-arrival.json"),
        ),
        ("/3/movie/329865", 200, b"{not json".to_vec()),
    ])
    .await;
    let m = tmdb_matcher(&db, &paths, &base);
    let e = m.match_item(&db.match_target(movie).await.unwrap()).await;
    assert!(matches!(e, Err(MetadataError::Parse(_))), "{e:?}");
    assert_eq!(
        db.item_detail(movie).await.unwrap().match_status,
        "unmatched"
    );

    // A match the user picked is kept, as for every other error.
    db.mark_manual_match(movie).await.unwrap();
    let entries = m
        .search(LookupKind::Movie, "Arrival", Some(2016), None)
        .await
        .unwrap();
    assert_eq!(entries.len(), 2, "{entries:?}");
    let e = m.match_item(&db.match_target(movie).await.unwrap()).await;
    assert!(e.is_err());
    assert_eq!(db.item_detail(movie).await.unwrap().match_status, "manual");
}

/// A service that accepts the connection but never answers.
async fn silent_service() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });
    base
}

/// A service that is busy (429) or fails (5xx) is waited for and retried
/// through the provider's rate limiter, and the answer is then used.
#[tokio::test]
async fn a_429_or_5xx_answer_is_waited_for_and_retried() {
    let (db, paths, _tmp, _lib, _folder) = setup(LibraryKind::Movies).await;
    let (base, log) = serve_all(vec![(
        "/3/search/movie",
        vec![
            (429, Some("1"), b"{}".to_vec()),
            (500, None, b"{}".to_vec()),
            (200, None, fixture("tmdb-search-movie-arrival.json")),
        ],
    )])
    .await;
    let m = tmdb_matcher(&db, &paths, &base);

    let start = std::time::Instant::now();
    let found = m
        .search(LookupKind::Movie, "Arrival", Some(2016), None)
        .await
        .unwrap();
    assert!(!found.is_empty(), "the third answer was not used");
    assert_eq!(
        log.0.lock().unwrap().len(),
        3,
        "the 429 and the 500 were not retried"
    );
    // Retry-After: 1, then the default wait of 2 s; both are real time
    // here, so the run really paused between the tries.
    assert!(
        start.elapsed() >= Duration::from_secs(3),
        "the retries did not wait: {:?}",
        start.elapsed()
    );
}

/// A timeout is one slow answer, not an outage: the item stays `unmatched`
/// (never `failed`) for the next run, and the other items, looked up
/// through another provider, are matched in the same run.
#[tokio::test]
async fn a_timeout_leaves_the_item_unmatched_and_does_not_stop_the_run() {
    let (db, paths, _tmp, lib, folder) = setup(LibraryKind::Movies).await;
    let movie = add(
        &db,
        lib,
        folder,
        "/media/Arrival.2016.mkv",
        ItemPlacement::Movie {
            title: "Arrival".into(),
            year: Some(2016),
        },
    )
    .await;
    let track = add(
        &db,
        lib,
        folder,
        "/media/Radiohead/OK Computer/01 Airbag.flac",
        ItemPlacement::Track {
            artist: "Radiohead".into(),
            album: "OK Computer".into(),
            year: None,
            disc: None,
            track: Some(1),
            title: "Airbag".into(),
            genre: None,
        },
    )
    .await;
    let album = db.item_detail(track).await.unwrap().ancestors[1].id;
    // The film is tried first, so the run is shown to go on after it.
    sqlx::query("UPDATE media_items SET added_at = added_at + 1 WHERE id = ?")
        .bind(movie)
        .execute(db.pool())
        .await
        .unwrap();

    let slow = silent_service().await;
    let (base, _log) = serve_all(vec![
        (
            "/ws/2/release-group",
            vec![(200, None, fixture("mb-search-ok-computer.json"))],
        ),
        (
            "/ws/2/release-group/b1392450-e666-3926-a536-22c65f834433",
            vec![(200, None, fixture("mb-release-group-ok-computer.json"))],
        ),
        (
            "/release-group/b1392450-e666-3926-a536-22c65f834433/front-500",
            vec![(200, None, fixture("poster.jpg"))],
        ),
    ])
    .await;
    let config = ProviderConfig {
        tmdb_api_key: Some("secret-v3-key".into()),
        language: "en-US".into(),
        enabled: vec![],
    };
    let mut m = Matcher::new(db.clone(), paths, config).unwrap();
    m.http = fast_http(&db).with_timeout(Duration::from_millis(100));
    m.tmdb = Some(Tmdb::with_base(
        &format!("{slow}/3"),
        "secret-v3-key",
        "en-US",
    ));
    m.musicbrainz = MusicBrainz::new(&format!("{base}/ws/2"), &base);

    let report = m
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert_eq!(
        (report.stopped.is_none(), report.errors.len()),
        (true, 1),
        "{report:?}"
    );
    assert_eq!(report.errors[0].0, "Arrival", "{report:?}");
    assert!(
        report.errors[0].1.contains("did not answer in time"),
        "{report:?}"
    );
    // The song matched, after the film's timeout.
    assert_eq!(report.matched, 1, "{report:?}");
    assert_eq!(db.item_detail(album).await.unwrap().match_status, "matched");

    // The film was not marked failed, so the next run tries it again and no
    // answer after "no match" was recorded for it.
    let d = db.item_detail(movie).await.unwrap();
    assert_eq!(d.match_status, "unmatched");
    assert_eq!(d.summary.title, "Arrival", "nothing was applied");
    let pending = db.match_targets(lib, false).await.unwrap();
    assert_eq!(pending.len(), 1, "{pending:?}");
    assert_eq!(pending[0].id, movie);

    // The second run tries it again, as promised.
    let again = m
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert_eq!(again.errors.len(), 1, "{again:?}");
    assert_eq!(again.errors[0].0, "Arrival", "{again:?}");
}
