//! MusicBrainz (<https://musicbrainz.org/doc/MusicBrainz_API>) for albums
//! and artists, and the Cover Art Archive for album covers. No key; at most
//! one request per second and a descriptive User-Agent are required. Core
//! data is CC0.

use kinora_db::ItemMetadata;
use serde_json::Value;

use crate::http::{DETAILS_TTL, Http, SEARCH_TTL, encode};
use crate::{
    Candidate, Details, ImageCandidate, LookupKind, MAX_CANDIDATES, MAX_TEXT, MetadataError,
    Result, non_empty, text, year_of,
};

pub const PROVIDER: &str = "musicbrainz";

pub struct MusicBrainz {
    base: String,
    cover_base: String,
}

impl Default for MusicBrainz {
    fn default() -> Self {
        Self::new(
            "https://musicbrainz.org/ws/2",
            "https://coverartarchive.org",
        )
    }
}

/// Lucene phrase with quotes and backslashes escaped.
fn phrase(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl MusicBrainz {
    pub fn new(base: &str, cover_base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').into(),
            cover_base: cover_base.trim_end_matches('/').into(),
        }
    }

    async fn get(&self, http: &Http, path: &str, ttl: i64) -> Result<Option<Value>> {
        http.get_json(PROVIDER, &format!("{}{path}", self.base), path, &[], ttl)
            .await
    }

    pub async fn search_albums(
        &self,
        http: &Http,
        album: &str,
        artist: Option<&str>,
    ) -> Result<Vec<Candidate>> {
        let mut q = format!("releasegroup:{}", phrase(album));
        if let Some(a) = artist.filter(|a| !a.trim().is_empty()) {
            q.push_str(&format!(" AND artist:{}", phrase(a)));
        }
        let path = format!("/release-group?query={}&fmt=json&limit=10", encode(&q));
        let Some(v) = self.get(http, &path, SEARCH_TTL).await? else {
            return Ok(vec![]);
        };
        parse_album_search(&v, &self.cover_base)
    }

    pub async fn search_artists(&self, http: &Http, artist: &str) -> Result<Vec<Candidate>> {
        let path = format!(
            "/artist?query={}&fmt=json&limit=10",
            encode(&format!("artist:{}", phrase(artist)))
        );
        let Some(v) = self.get(http, &path, SEARCH_TTL).await? else {
            return Ok(vec![]);
        };
        parse_artist_search(&v)
    }

    /// Every image the Cover Art Archive has for an album, front covers
    /// first.
    pub async fn covers(&self, http: &Http, release_group: &str) -> Result<Vec<ImageCandidate>> {
        let path = format!("/release-group/{}", encode(release_group));
        Ok(http
            .get_json(
                "coverartarchive",
                &format!("{}{path}", self.cover_base),
                &path,
                &[],
                DETAILS_TTL,
            )
            .await?
            .map(|v| parse_covers(&v))
            .unwrap_or_default())
    }

    pub async fn album(&self, http: &Http, release_group: &str) -> Result<Option<Details>> {
        let path = format!(
            "/release-group/{}?inc=genres+artist-credits&fmt=json",
            encode(release_group)
        );
        match self.get(http, &path, DETAILS_TTL).await? {
            Some(v) => parse_album(&v, &self.cover_base).map(Some),
            None => Ok(None),
        }
    }

    pub async fn artist(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!("/artist/{}?inc=genres&fmt=json", encode(id));
        match self.get(http, &path, DETAILS_TTL).await? {
            Some(v) => parse_artist(&v).map(Some),
            None => Ok(None),
        }
    }
}

fn artist_credit(v: &Value) -> Option<String> {
    let mut out = String::new();
    let mut kept = 0;
    for c in v["artist-credit"].as_array()? {
        for part in [
            c["name"].as_str().unwrap_or(""),
            c["joinphrase"].as_str().unwrap_or(""),
        ] {
            for ch in part.chars() {
                if kept >= MAX_TEXT {
                    break;
                }
                out.push(ch);
                kept += 1;
            }
        }
        // A hostile answer with a million credited artists stops at the cap.
        if kept >= MAX_TEXT {
            break;
        }
    }
    non_empty(Some(&out))
}

/// The five genres with the highest count, without holding the whole list: a
/// hostile answer can name a million genres.
fn top_genres(v: &Value) -> Option<Vec<String>> {
    let mut best: Vec<(i64, String)> = Vec::with_capacity(5);
    for x in v["genres"].as_array()? {
        let Some(name) = x["name"].as_str() else {
            continue;
        };
        let count = x["count"].as_i64().unwrap_or(0);
        if best.len() == 5 && count <= best[4].0 {
            continue;
        }
        let name = title_case(&text(name));
        if name.is_empty() {
            continue;
        }
        let pos = best.partition_point(|(c, _)| *c >= count);
        best.insert(pos, (count, name));
        best.truncate(5);
    }
    let names: Vec<String> = best.into_iter().map(|(_, n)| n).collect();
    (!names.is_empty()).then_some(names)
}

/// MusicBrainz genres are lower case ("alternative rock").
fn title_case(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

fn cover(cover_base: &str, release_group: &str) -> String {
    format!("{cover_base}/release-group/{release_group}/front-500")
}

/// A 250 px cover for search results.
fn cover_thumbnail(cover_base: &str, release_group: &str) -> String {
    format!("{cover_base}/release-group/{release_group}/front-250")
}

pub(crate) fn parse_album_search(v: &Value, cover_base: &str) -> Result<Vec<Candidate>> {
    let results = v["release-groups"].as_array().ok_or_else(|| {
        MetadataError::Parse(format!("{PROVIDER} answered without a result list"))
    })?;
    Ok(results
        .iter()
        .take(MAX_CANDIDATES)
        .filter_map(|r| {
            let id = non_empty(r["id"].as_str())?;
            Some(Candidate {
                provider: PROVIDER.into(),
                kind: LookupKind::Album,
                title: non_empty(r["title"].as_str())?,
                year: year_of(r["first-release-date"].as_str()),
                overview: non_empty(r["primary-type"].as_str()),
                image_url: Some(cover_thumbnail(cover_base, &id)),
                subtitle: artist_credit(r),
                provider_score: r["score"].as_f64().map(|s| s / 100.0),
                country: None,
                id,
            })
        })
        .collect())
}

pub(crate) fn parse_artist_search(v: &Value) -> Result<Vec<Candidate>> {
    let results = v["artists"].as_array().ok_or_else(|| {
        MetadataError::Parse(format!("{PROVIDER} answered without a result list"))
    })?;
    Ok(results
        .iter()
        .take(MAX_CANDIDATES)
        .filter_map(|a| {
            Some(Candidate {
                provider: PROVIDER.into(),
                id: non_empty(a["id"].as_str())?,
                kind: LookupKind::Artist,
                title: non_empty(a["name"].as_str())?,
                year: year_of(a["life-span"]["begin"].as_str()),
                overview: non_empty(a["type"].as_str()),
                image_url: None,
                subtitle: non_empty(a["disambiguation"].as_str())
                    .or_else(|| non_empty(a["country"].as_str())),
                provider_score: a["score"].as_f64().map(|s| s / 100.0),
                country: None,
            })
        })
        .collect())
}

/// An answer must carry a MusicBrainz id, a string. An answer without one is
/// unreadable, rather than an entry without metadata.
fn answer_id(v: &Value) -> Result<String> {
    non_empty(v["id"].as_str())
        .ok_or_else(|| MetadataError::Parse(format!("{PROVIDER} answered without an id")))
}

pub(crate) fn parse_album(v: &Value, cover_base: &str) -> Result<Details> {
    let id = answer_id(v)?;
    Ok(Details {
        provider: PROVIDER.into(),
        meta: ItemMetadata {
            title: non_empty(v["title"].as_str()),
            year: year_of(v["first-release-date"].as_str()),
            release_date: non_empty(v["first-release-date"].as_str()),
            genres: top_genres(v),
            external_ids: vec![("musicbrainz".into(), id.clone())],
            ..Default::default()
        },
        poster_url: Some(cover(cover_base, &id)),
        backdrop_url: None,
        children: vec![],
        id,
    })
}

pub(crate) fn parse_artist(v: &Value) -> Result<Details> {
    let id = answer_id(v)?;
    Ok(Details {
        provider: PROVIDER.into(),
        meta: ItemMetadata {
            title: non_empty(v["name"].as_str()),
            overview: non_empty(v["disambiguation"].as_str()),
            genres: top_genres(v),
            external_ids: vec![("musicbrainz".into(), id.clone())],
            ..Default::default()
        },
        // MusicBrainz has no artist images; a later provider (Wikidata,
        // fanart.tv) can add them.
        poster_url: None,
        backdrop_url: None,
        children: vec![],
        id,
    })
}

/// A Cover Art Archive listing: the 500 px rendition, front covers first.
pub(crate) fn parse_covers(v: &Value) -> Vec<ImageCandidate> {
    let https = |u: String| match u.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => u,
    };
    let mut out: Vec<(bool, ImageCandidate)> = v["images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let t = &e["thumbnails"];
            let url = non_empty(t["500"].as_str())
                .or_else(|| non_empty(t["large"].as_str()))
                .or_else(|| non_empty(e["image"].as_str()))?;
            let preview = non_empty(t["250"].as_str())
                .or_else(|| non_empty(t["small"].as_str()))
                .unwrap_or_else(|| url.clone());
            Some((
                e["front"].as_bool().unwrap_or(false),
                ImageCandidate {
                    provider: PROVIDER.into(),
                    kind: "cover".into(),
                    url: https(url),
                    preview: https(preview),
                    width: None,
                    height: None,
                    language: None,
                },
            ))
        })
        .collect();
    out.sort_by_key(|(front, _)| !front);
    out.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_art_archive_listing_puts_the_front_first() {
        let v: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/caa-release-group-ok-computer.json"
        ))
        .unwrap();
        let covers = parse_covers(&v);
        assert!(covers.len() >= 2, "{covers:?}");
        assert!(covers[0].url.ends_with("-500.jpg"), "{}", covers[0].url);
        assert!(covers[0].preview.ends_with("-250.jpg"));
        assert!(
            covers
                .iter()
                .all(|c| c.url.starts_with("https://") && c.kind == "cover")
        );
    }

    #[test]
    fn escapes_phrases() {
        assert_eq!(phrase(r#"Say "Hi""#), r#""Say \"Hi\"""#);
    }

    #[test]
    fn genre_case() {
        assert_eq!(title_case("alternative rock"), "Alternative Rock");
    }

    fn many_genres() -> Value {
        Value::Array(
            (0..10_000)
                .map(|i| serde_json::json!({"name": format!("Genre {i}"), "count": i}))
                .collect(),
        )
    }

    #[test]
    fn hostile_answers_are_capped_and_never_panic() {
        let v = serde_json::json!({
            "id": "rg",
            "title": "t".repeat(1 << 20),
            "first-release-date": "2000-01-01",
            "genres": many_genres(),
        });
        let start = std::time::Instant::now();
        let d = parse_album(&v, "https://coverartarchive.org").unwrap();
        assert!(start.elapsed().as_secs() < 2, "took {:?}", start.elapsed());
        assert_eq!(d.meta.title.unwrap().chars().count(), MAX_TEXT);
        assert_eq!(
            d.meta.genres.unwrap(),
            [
                "Genre 9999",
                "Genre 9998",
                "Genre 9997",
                "Genre 9996",
                "Genre 9995"
            ]
        );

        // 10 000 credited artists, and a credit name a megabyte long.
        let credit: Vec<Value> = (0..10_000)
            .map(|i| serde_json::json!({"name": format!("Artist {i}"), "joinphrase": " & "}))
            .collect();
        let v = serde_json::json!({
            "release-groups": [{
                "id": "rg",
                "title": "OK Computer",
                "artist-credit": credit,
                "first-release-date": "1997-05-21",
            }],
        });
        let found = parse_album_search(&v, "https://coverartarchive.org").unwrap();
        assert_eq!(found.len(), 1);
        let subtitle = found[0].subtitle.as_ref().unwrap();
        // The trailing " & " is trimmed, so the credit stops just under the cap.
        assert!(subtitle.chars().count() <= MAX_TEXT, "{:?}", subtitle.len());
        assert!(
            subtitle.chars().count() >= MAX_TEXT - 10,
            "{:?}",
            subtitle.len()
        );

        // 10 000 results are taken up to the cap.
        let releases: Vec<Value> = (0..10_000)
            .map(|i| serde_json::json!({"id": format!("rg{i}"), "title": format!("Album {i}")}))
            .collect();
        let found =
            parse_album_search(&serde_json::json!({"release-groups": releases}), "").unwrap();
        assert_eq!(found.len(), MAX_CANDIDATES);
        let artists: Vec<Value> = (0..10_000)
            .map(|i| serde_json::json!({"id": format!("a{i}"), "name": format!("Artist {i}")}))
            .collect();
        let found = parse_artist_search(&serde_json::json!({"artists": artists})).unwrap();
        assert_eq!(found.len(), MAX_CANDIDATES);
    }

    #[test]
    fn missing_fields_and_wrong_types_are_read_or_refused() {
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"id": 42, "title": "OK Computer"}),
            serde_json::json!({"id": "", "title": "OK Computer"}),
            serde_json::json!(["OK Computer"]),
        ] {
            assert!(
                matches!(parse_album(&bad, ""), Err(MetadataError::Parse(_))),
                "{bad}"
            );
            assert!(
                matches!(parse_artist(&bad), Err(MetadataError::Parse(_))),
                "{bad}"
            );
        }
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"release-groups": "OK Computer"}),
            serde_json::json!({"artists": {}}),
        ] {
            assert!(
                matches!(parse_album_search(&bad, ""), Err(MetadataError::Parse(_))),
                "{bad}"
            );
            assert!(
                matches!(parse_artist_search(&bad), Err(MetadataError::Parse(_))),
                "{bad}"
            );
        }
        // Entries without an id or a title are dropped, the rest kept; an
        // empty list is a readable answer with no results.
        let v = serde_json::json!({"release-groups": [
            {"title": "OK Computer"},
            {"id": "rg1"},
            {"id": "rg2", "title": 7},
            {"id": "rg3", "title": "OK Computer", "score": 90},
        ]});
        let found = parse_album_search(&v, "").unwrap();
        let ids: Vec<&str> = found.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["rg3"]);
        assert!(
            parse_album_search(&serde_json::json!({"release-groups": []}), "")
                .unwrap()
                .is_empty()
        );

        // Missing and mistyped fields inside an album are just absent.
        let d = parse_album(
            &serde_json::json!({"id": "rg", "title": 7, "genres": 3, "first-release-date": 1997}),
            "",
        )
        .unwrap();
        assert!(d.meta.title.is_none());
        assert!(d.meta.genres.is_none());
        assert!(d.meta.year.is_none());
    }
}
