//! Phase 4 acceptance, measured against the same local TMDB mock the other
//! metadata tests use: a folder of correctly named films is identified and
//! matched automatically.
//!
//! The fixture holds 130 films with their TMDB id, title and year, including remakes
//! with the same title and different years, sequels that share a title
//! prefix, parts of one story, and titles with punctuation and accents. The mock returns every
//! title match for a query (remakes listed first), so keeping the right one
//! apart is the matcher's job: its title and year scoring, not the mock's
//! filtering, decides.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement};
use kinora_media::{Identification, identify};
use kinora_metadata::http::Http;
use kinora_metadata::tmdb::Tmdb;
use kinora_metadata::tvmaze::Tvmaze;
use kinora_metadata::{Matcher, ProviderConfig};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{name}")).unwrap()
}

#[derive(Debug, Deserialize)]
struct Film {
    id: i64,
    title: String,
    year: i32,
    file: String,
}

/// A search key that ignores case, accents, punctuation and a leading
/// article, as TMDB's search does for the titles in the fixture.
fn search_key(title: &str) -> String {
    // TMDB's search finds "Ocean's Eleven" for "Oceans Eleven" and
    // "Schindlers List" for "Schindler's List", so an apostrophe joins
    // the word rather than splitting it.
    let spaced = title.replace(['\'', '’'], "").replace('&', " and ");
    let mut out = String::with_capacity(spaced.len());
    for c in spaced.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' => 's',
            'ž' => 'z',
            'æ' => {
                out.push('a');
                'e'
            }
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        out.push(c);
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let words = match words.first() {
        Some(&"the") | Some(&"a") | Some(&"an") if words.len() > 1 => &words[1..],
        _ => &words[..],
    };
    words.join(" ")
}

fn title_matches(query: &str, title: &str) -> bool {
    let (q, t) = (search_key(query), search_key(title));
    if q.is_empty() || t.is_empty() {
        return false;
    }
    q == t || t.starts_with(&format!("{q} ")) || q.starts_with(&format!("{t} "))
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(hi * 16 + lo);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn params(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (percent_decode(k), percent_decode(v)))
        .collect()
}

fn respond(films: &[Film], path: &str, query: &str) -> (u16, Vec<u8>) {
    if path == "/3/search/movie" {
        let params = params(query);
        let query = params.get("query").map(String::as_str).unwrap_or("");
        // Every title match is returned, whatever year the search asked for,
        // so the matcher has to keep remakes and sequels apart itself.
        let results: Vec<&Film> = films
            .iter()
            .filter(|f| title_matches(query, &f.title))
            .collect();
        let body = serde_json::json!({
            "page": 1,
            "results": results.iter().map(|f| serde_json::json!({
                "id": f.id,
                "title": f.title,
                "release_date": format!("{}-01-01", f.year),
                "overview": "",
            })).collect::<Vec<_>>(),
            "total_results": results.len(),
        });
        return (200, serde_json::to_vec(&body).unwrap());
    }
    if let Some(id) = path
        .strip_prefix("/3/movie/")
        .and_then(|id| id.parse::<i64>().ok())
    {
        return match films.iter().find(|f| f.id == id) {
            Some(f) => {
                let body = serde_json::json!({
                    "id": f.id,
                    "title": f.title,
                    "original_title": f.title,
                    "release_date": format!("{}-01-01", f.year),
                    "overview": "",
                    "tagline": "",
                    "vote_average": 7.0,
                    "genres": [],
                    "credits": {"cast": [], "crew": []},
                    "release_dates": {"results": []},
                });
                (200, serde_json::to_vec(&body).unwrap())
            }
            None => (404, b"{}".to_vec()),
        };
    }
    (404, b"{}".to_vec())
}

/// A minimal HTTP/1.1 server that answers every request with `respond`
/// (path and query in, status and JSON out).
async fn serve(respond: impl Fn(&str, &str) -> (u16, Vec<u8>) + Send + Sync + 'static) -> String {
    let respond = Arc::new(respond);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let respond = respond.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > 64 * 1024 {
                        return;
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let target = head
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .nth(1)
                    .unwrap_or("/");
                let (path, query) = target.split_once('?').unwrap_or((target, ""));
                let (status, body) = respond(path, query);
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });
    base
}

fn fast_http(db: &Database) -> Http {
    let mut http = Http::new(Some(db.clone())).unwrap();
    for p in ["tvmaze", "tmdb", "musicbrainz", "coverartarchive"] {
        http = http.with_interval(p, Duration::ZERO);
    }
    http
}

/// A library with a file for each film, identified by its name exactly as a
/// scan does. Gives the library and each film with its item.
async fn place_films<'a>(db: &Database, films: &'a [Film]) -> (i64, Vec<(i64, &'a Film)>) {
    let lib = db
        .create_library("Acceptance", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/media").await.unwrap().id;
    let mut placed = Vec::with_capacity(films.len());
    for film in films {
        let identified = identify(LibraryKind::Movies, Path::new(&film.file), None);
        let Identification::Movie { title, year } = identified else {
            panic!("{} is not identified as a movie: {identified:?}", film.file);
        };
        let file = db
            .upsert_file(&FileRecord {
                library_id: lib,
                folder_id: Some(folder),
                path: format!("/media/{}", film.file),
                size_bytes: 1,
                modified_at: 1,
                kind: "video".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let item = db
            .place_file(lib, file, &ItemPlacement::Movie { title, year })
            .await
            .unwrap();
        placed.push((item, film));
    }
    (lib, placed)
}

#[tokio::test]
async fn a_folder_of_correctly_named_films_matches_automatically() {
    let films: Vec<Film> = serde_json::from_slice(&fixture("acceptance/catalog.json")).unwrap();
    assert!(
        films.len() >= 100,
        "the fixture must hold at least 100 films, it holds {}",
        films.len()
    );
    let mut repeats: HashMap<&str, usize> = HashMap::new();
    for f in &films {
        *repeats.entry(f.title.as_str()).or_default() += 1;
    }
    assert!(
        repeats.values().filter(|n| **n > 1).count() >= 10,
        "the fixture must include remakes with the same title"
    );
    assert!(
        films
            .iter()
            .any(|f| f.title.chars().any(|c| !c.is_alphanumeric() && c != ' ')),
        "the fixture must include a title with punctuation"
    );

    let catalog = Arc::new(films);
    let films = catalog.clone();
    let base = serve(move |path, query| respond(&films, path, query)).await;

    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(tmp.path());
    paths.ensure().unwrap();
    let db = Database::open_in_memory().await.unwrap();
    let (lib, expected) = place_films(&db, &catalog).await;

    let config = ProviderConfig {
        tmdb_api_key: Some("mock-tmdb-key".into()),
        language: "en-US".into(),
        enabled: vec![],
    };
    let mut matcher = Matcher::new(db.clone(), paths.clone(), config).unwrap();
    matcher.http = fast_http(&db);
    matcher.tmdb = Some(
        Tmdb::with_base(&format!("{base}/3"), "mock-tmdb-key", "en-US")
            .with_image_base(&format!("{base}/img")),
    );

    let report = matcher
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();

    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.stopped.is_none(), "{:?}", report.stopped);
    assert!(!report.cancelled);
    let total = expected.len();
    let rate = report.matched as f64 / total as f64;
    assert!(
        rate >= 0.95,
        "{} of {} matched ({:.1} %): {report:?}",
        report.matched,
        total,
        rate * 100.0
    );

    // No wrong match: every item carries the id of its own film.
    for (item, film) in expected {
        let Film {
            id, title, year, ..
        } = film;
        let detail = db.item_detail(item).await.unwrap();
        assert_eq!(
            detail.match_status, "matched",
            "{title} ({year}) is {}",
            detail.match_status
        );
        let stored = detail
            .external_ids
            .iter()
            .find(|x| x.provider == "tmdb")
            .map(|x| x.external_id.as_str());
        let wanted = id.to_string();
        assert_eq!(
            stored,
            Some(wanted.as_str()),
            "wrong match for {title} ({year})"
        );
    }
}

/// The same films against the real TMDB, with Kinora's own pace and images:
///
/// ```text
/// KINORA_TMDB_KEY=... cargo test -p kinora-metadata --test acceptance -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "talks to the real TMDB API and needs a key in KINORA_TMDB_KEY"]
async fn live_tmdb_matches_a_folder_of_correctly_named_films() {
    let key = std::env::var("KINORA_TMDB_KEY").expect("KINORA_TMDB_KEY holds a TMDB key");
    let films: Vec<Film> = serde_json::from_slice(&fixture("acceptance/catalog.json")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(tmp.path());
    paths.ensure().unwrap();
    let db = Database::open_in_memory().await.unwrap();
    let (lib, expected) = place_films(&db, &films).await;
    let config = ProviderConfig {
        tmdb_api_key: Some(key),
        language: "en-US".into(),
        enabled: vec![],
    };
    let matcher = Matcher::new(db.clone(), paths, config).unwrap();
    let started = std::time::Instant::now();
    let report = matcher
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    println!("{report:?} in {:.0?}", started.elapsed());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let (mut unmatched, mut wrong) = (Vec::new(), Vec::new());
    for (item, film) in &expected {
        let detail = db.item_detail(*item).await.unwrap();
        let id = detail
            .external_ids
            .iter()
            .find(|x| x.provider == "tmdb")
            .map(|x| x.external_id.clone());
        match id {
            None => unmatched.push(film),
            Some(id) if id != film.id.to_string() => {
                wrong.push((id, detail.summary.title, detail.summary.year, film));
            }
            Some(_) => {}
        }
    }
    let total = expected.len();
    let right = total - unmatched.len() - wrong.len();
    let rate = right as f64 / total as f64;
    println!("{right} of {total} films right ({:.1} %)", rate * 100.0);
    assert!(wrong.is_empty(), "wrong matches: {wrong:#?}");
    assert!(rate >= 0.95, "not matched: {unmatched:#?}");
}

#[derive(Debug, Deserialize)]
struct Show {
    id: i64,
    title: String,
    year: i32,
    country: String,
    file: String,
}

impl Show {
    /// The show as TVmaze describes it: the title without a year or country,
    /// even when several shows share it.
    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "name": self.title,
            "premiered": format!("{}-01-01", self.year),
            "genres": [],
            "network": {"name": "Network", "country": {"code": self.country}},
            "externals": {},
            "summary": "",
        })
    }
}

/// The TVmaze routes. A search gives every show whose title is the query or
/// starts with it, in catalogue order: neither year nor country filters, and
/// a query with a country in it finds nothing unless the title has it too.
fn respond_tvmaze(shows: &[Show], path: &str, query: &str) -> (u16, Vec<u8>) {
    if path == "/search/shows" {
        let params = params(query);
        let q = search_key(params.get("q").map(String::as_str).unwrap_or(""));
        let found: Vec<_> = shows
            .iter()
            .filter(|s| {
                let title = search_key(&s.title);
                title == q || title.starts_with(&format!("{q} "))
            })
            .map(|s| serde_json::json!({"score": 1.0, "show": s.json()}))
            .collect();
        return (200, serde_json::to_vec(&found).unwrap());
    }
    let show = path
        .strip_prefix("/shows/")
        .and_then(|id| id.parse::<i64>().ok())
        .and_then(|id| shows.iter().find(|s| s.id == id));
    match show {
        Some(s) => (200, serde_json::to_vec(&s.json()).unwrap()),
        None => (404, b"{}".to_vec()),
    }
}

#[tokio::test]
async fn a_folder_of_correctly_named_shows_matches_automatically() {
    let shows: Vec<Show> = serde_json::from_slice(&fixture("acceptance/shows.json")).unwrap();
    assert!(shows.len() >= 60, "only {} shows", shows.len());
    let catalog = Arc::new(shows);
    let shows = catalog.clone();
    let base = serve(move |path, query| respond_tvmaze(&shows, path, query)).await;

    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(tmp.path());
    paths.ensure().unwrap();
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let mut expected = Vec::with_capacity(catalog.len());
    for show in catalog.iter() {
        let identified = identify(LibraryKind::Tv, Path::new(&show.file), None);
        let Identification::Episode {
            show: name,
            year,
            season,
            episode,
            episode_end,
            title,
        } = identified
        else {
            panic!("{} is not an episode: {identified:?}", show.file);
        };
        let file = db
            .upsert_file(&FileRecord {
                library_id: lib,
                folder_id: Some(folder),
                path: format!("/tv/{}", show.file),
                size_bytes: 1,
                modified_at: 1,
                kind: "video".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let placement = ItemPlacement::Episode {
            show: name,
            show_year: year,
            season,
            episode,
            episode_end,
            title,
        };
        let item = db.place_file(lib, file, &placement).await.unwrap();
        let parents = db.item_detail(item).await.unwrap().ancestors;
        expected.push((parents[0].id, show, placement));
    }

    let config = ProviderConfig {
        tmdb_api_key: None,
        language: "en-US".into(),
        enabled: vec![],
    };
    let mut matcher = Matcher::new(db.clone(), paths.clone(), config).unwrap();
    matcher.http = fast_http(&db);
    matcher.tvmaze = Tvmaze::new(&base);
    let report = matcher
        .match_library(lib, false, &AtomicBool::new(false), &|_, _, _| {})
        .await
        .unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.stopped.is_none(), "{:?}", report.stopped);

    // Every show has its own item with its own id, or none at all.
    let mut unmatched = Vec::new();
    let mut wrong = Vec::new();
    for (item, show, placement) in &expected {
        let detail = db.item_detail(*item).await.unwrap();
        let id = detail
            .external_ids
            .iter()
            .find(|x| x.provider == "tvmaze")
            .map(|x| x.external_id.clone());
        match id {
            None => unmatched.push(placement),
            Some(id) if id != show.id.to_string() => wrong.push((id, show, placement)),
            Some(_) => {}
        }
    }
    assert!(wrong.is_empty(), "wrong matches: {wrong:#?}");
    let total = expected.len();
    let rate = (total - unmatched.len()) as f64 / total as f64;
    println!("{:.1} % of {total} shows matched", rate * 100.0);
    assert!(rate >= 0.95, "{:.1} %: {unmatched:#?}", rate * 100.0);
}
