//! MusicBrainz (<https://musicbrainz.org/doc/MusicBrainz_API>) for albums
//! and artists, and the Cover Art Archive for album covers. No key; at most
//! one request per second and a descriptive User-Agent are required. Core
//! data is CC0.

use kinora_db::ItemMetadata;
use serde_json::Value;

use crate::http::{DETAILS_TTL, Http, SEARCH_TTL, encode};
use crate::{Candidate, Details, ImageCandidate, LookupKind, Result, non_empty, year_of};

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
        Ok(parse_album_search(&v, &self.cover_base))
    }

    pub async fn search_artists(&self, http: &Http, artist: &str) -> Result<Vec<Candidate>> {
        let path = format!(
            "/artist?query={}&fmt=json&limit=10",
            encode(&format!("artist:{}", phrase(artist)))
        );
        let Some(v) = self.get(http, &path, SEARCH_TTL).await? else {
            return Ok(vec![]);
        };
        Ok(parse_artist_search(&v))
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
        let v = self.get(http, &path, DETAILS_TTL).await?;
        Ok(v.as_ref().map(|v| parse_album(v, &self.cover_base)))
    }

    pub async fn artist(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!("/artist/{}?inc=genres&fmt=json", encode(id));
        Ok(self
            .get(http, &path, DETAILS_TTL)
            .await?
            .as_ref()
            .map(parse_artist))
    }
}

fn artist_credit(v: &Value) -> Option<String> {
    let parts: Vec<String> = v["artist-credit"]
        .as_array()?
        .iter()
        .map(|c| {
            format!(
                "{}{}",
                c["name"].as_str().unwrap_or(""),
                c["joinphrase"].as_str().unwrap_or("")
            )
        })
        .collect();
    non_empty(Some(&parts.concat()))
}

fn top_genres(v: &Value) -> Option<Vec<String>> {
    let mut g: Vec<(i64, String)> = v["genres"]
        .as_array()?
        .iter()
        .filter_map(|x| {
            Some((
                x["count"].as_i64().unwrap_or(0),
                title_case(x["name"].as_str()?),
            ))
        })
        .collect();
    g.sort_by_key(|x| std::cmp::Reverse(x.0));
    let names: Vec<String> = g.into_iter().take(5).map(|(_, n)| n).collect();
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

pub(crate) fn parse_album_search(v: &Value, cover_base: &str) -> Vec<Candidate> {
    v["release-groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id = r["id"].as_str()?.to_string();
            Some(Candidate {
                provider: PROVIDER.into(),
                kind: LookupKind::Album,
                title: r["title"].as_str()?.to_string(),
                year: year_of(r["first-release-date"].as_str()),
                overview: non_empty(r["primary-type"].as_str()),
                image_url: Some(cover_thumbnail(cover_base, &id)),
                subtitle: artist_credit(r),
                provider_score: r["score"].as_f64().map(|s| s / 100.0),
                id,
            })
        })
        .collect()
}

pub(crate) fn parse_artist_search(v: &Value) -> Vec<Candidate> {
    v["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some(Candidate {
                provider: PROVIDER.into(),
                id: a["id"].as_str()?.to_string(),
                kind: LookupKind::Artist,
                title: a["name"].as_str()?.to_string(),
                year: year_of(a["life-span"]["begin"].as_str()),
                overview: non_empty(a["type"].as_str()),
                image_url: None,
                subtitle: non_empty(a["disambiguation"].as_str())
                    .or_else(|| non_empty(a["country"].as_str())),
                provider_score: a["score"].as_f64().map(|s| s / 100.0),
            })
        })
        .collect()
}

pub(crate) fn parse_album(v: &Value, cover_base: &str) -> Details {
    let id = v["id"].as_str().unwrap_or_default().to_string();
    Details {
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
    }
}

pub(crate) fn parse_artist(v: &Value) -> Details {
    let id = v["id"].as_str().unwrap_or_default().to_string();
    Details {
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
    }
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
}
