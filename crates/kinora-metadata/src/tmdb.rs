//! The Movie Database (<https://developer.themoviedb.org>): movies and TV.
//!
//! Each user supplies their own key: either a v3 API key (sent as the
//! `api_key` query parameter) or a v4 read access token (sent as a bearer
//! token). Kinora must show "This product uses the TMDB API but is not
//! endorsed or certified by TMDB." (Settings → About).

use kinora_db::{CreditInput, ItemMetadata, ProviderCollection};
use serde_json::Value;

use crate::http::{DETAILS_TTL, Http, SEARCH_TTL, encode};
use crate::{
    Candidate, ChildMeta, Details, ImageCandidate, LookupKind, MAX_CANDIDATES, MAX_CREDITS,
    MAX_GENRES, MetadataError, Result, non_empty, year_of,
};

pub const PROVIDER: &str = "tmdb";
const IMAGE_BASE: &str = "https://image.tmdb.org/t/p";

pub struct Tmdb {
    base: String,
    image_base: String,
    key: String,
    language: String,
}

impl Tmdb {
    pub fn new(key: &str, language: &str) -> Self {
        Self::with_base("https://api.themoviedb.org/3", key, language)
    }

    pub fn with_base(base: &str, key: &str, language: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            image_base: IMAGE_BASE.to_string(),
            key: key.trim().to_string(),
            language: if language.is_empty() {
                "en-US".into()
            } else {
                language.to_string()
            },
        }
    }

    /// Serve images from somewhere else (tests).
    pub fn with_image_base(mut self, image_base: &str) -> Self {
        self.image_base = image_base.trim_end_matches('/').to_string();
        self
    }

    /// v4 read tokens are JWTs; everything else is treated as a v3 key.
    fn is_bearer(&self) -> bool {
        self.key.starts_with("eyJ")
    }

    /// GET `path_and_query` with the language added. The cache key never
    /// includes the API key.
    async fn get(&self, http: &Http, path_and_query: &str, ttl: i64) -> Result<Option<Value>> {
        let sep = if path_and_query.contains('?') {
            '&'
        } else {
            '?'
        };
        let with_lang = format!("{path_and_query}{sep}language={}", encode(&self.language));
        let bearer = format!("Bearer {}", self.key);
        if self.is_bearer() {
            let url = format!("{}{with_lang}", self.base);
            http.get_json(
                PROVIDER,
                &url,
                &with_lang,
                &[("Authorization", &bearer)],
                ttl,
            )
            .await
        } else {
            let url = format!("{}{with_lang}&api_key={}", self.base, encode(&self.key));
            http.get_json(PROVIDER, &url, &with_lang, &[], ttl).await
        }
    }

    pub async fn search(
        &self,
        http: &Http,
        kind: LookupKind,
        query: &str,
        year: Option<i64>,
    ) -> Result<Vec<Candidate>> {
        let (endpoint, year_param) = match kind {
            LookupKind::Movie => ("movie", "year"),
            LookupKind::Show => ("tv", "first_air_date_year"),
            _ => return Ok(vec![]),
        };
        let mut path = format!(
            "/search/{endpoint}?query={}&include_adult=false",
            encode(query)
        );
        if let Some(y) = year {
            path.push_str(&format!("&{year_param}={y}"));
        }
        let Some(v) = self.get(http, &path, SEARCH_TTL).await? else {
            return Ok(vec![]);
        };
        parse_search(&v, kind, &self.image_base)
    }

    /// The TMDB id for an IMDb (`tt…`) or TVDB id, via `/find`.
    pub async fn find(
        &self,
        http: &Http,
        kind: LookupKind,
        source: &str,
        id: &str,
    ) -> Result<Option<String>> {
        let external_source = match source {
            "imdb" => "imdb_id",
            "tvdb" => "tvdb_id",
            _ => return Ok(None),
        };
        let path = format!("/find/{}?external_source={external_source}", encode(id));
        let Some(v) = self.get(http, &path, DETAILS_TTL).await? else {
            return Ok(None);
        };
        let list = match kind {
            LookupKind::Movie => "movie_results",
            LookupKind::Show => "tv_results",
            _ => return Ok(None),
        };
        Ok(v[list][0]["id"].as_i64().map(|i| i.to_string()))
    }

    /// Every poster and backdrop of a movie, show or (with `season`) a
    /// season: images in the user's language, in English and without text.
    pub async fn images(
        &self,
        http: &Http,
        kind: LookupKind,
        id: &str,
        season: Option<i64>,
    ) -> Result<Vec<ImageCandidate>> {
        let base = match (kind, season) {
            (LookupKind::Movie, _) => format!("/movie/{}", encode(id)),
            (LookupKind::Show, None) => format!("/tv/{}", encode(id)),
            (LookupKind::Show, Some(n)) => format!("/tv/{}/season/{n}", encode(id)),
            _ => return Ok(vec![]),
        };
        let lang = self.language.split('-').next().unwrap_or("en");
        let path = format!(
            "{base}/images?include_image_language={}",
            encode(&format!("{lang},en,null"))
        );
        Ok(self
            .get(http, &path, DETAILS_TTL)
            .await?
            .map(|v| parse_images(&v, &self.image_base))
            .unwrap_or_default())
    }

    pub async fn movie(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!(
            "/movie/{}?append_to_response=credits,release_dates",
            encode(id)
        );
        match self.get(http, &path, DETAILS_TTL).await? {
            Some(v) => parse_movie(&v, &self.language, &self.image_base).map(Some),
            None => Ok(None),
        }
    }

    pub async fn show(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!(
            "/tv/{}?append_to_response=credits,external_ids,content_ratings",
            encode(id)
        );
        let Some(v) = self.get(http, &path, DETAILS_TTL).await? else {
            return Ok(None);
        };
        let mut details = parse_show(&v, &self.language, &self.image_base)?;
        // Episodes come per season.
        let seasons: Vec<i64> = v["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["season_number"].as_i64())
            .collect();
        for n in seasons {
            let path = format!("/tv/{}/season/{n}", encode(id));
            if let Some(s) = self.get(http, &path, DETAILS_TTL).await? {
                details
                    .children
                    .extend(parse_season_episodes(&s, &self.image_base));
            }
        }
        Ok(Some(details))
    }
}

/// Posters (`w780`, as automatic matching downloads them) and backdrops
/// (`w1280`), best voted first within each kind.
pub(crate) fn parse_images(v: &Value, img: &str) -> Vec<ImageCandidate> {
    let mut out = Vec::new();
    for (list, kind, size, preview) in [
        ("posters", "poster", "w780", "w342"),
        ("backdrops", "backdrop", "w1280", "w300"),
    ] {
        let mut entries: Vec<&Value> = v[list].as_array().into_iter().flatten().collect();
        entries.sort_by(|a, b| {
            let score = |x: &Value| x["vote_average"].as_f64().unwrap_or(0.0);
            score(b).total_cmp(&score(a))
        });
        for e in entries {
            let Some(path) = non_empty(e["file_path"].as_str()) else {
                continue;
            };
            out.push(ImageCandidate {
                provider: PROVIDER.into(),
                kind: kind.into(),
                url: format!("{img}/{size}{path}"),
                preview: format!("{img}/{preview}{path}"),
                width: e["width"].as_i64(),
                height: e["height"].as_i64(),
                language: non_empty(e["iso_639_1"].as_str()),
            });
        }
    }
    out
}

fn image(base: &str, path: Option<&str>, size: &str) -> Option<String> {
    non_empty(path).map(|p| format!("{base}/{size}{p}"))
}

/// The certification for the user's country (from the language tag's
/// region), falling back to the US.
fn certification<'a>(
    entries: impl Iterator<Item = (&'a str, &'a str)>,
    language: &str,
) -> Option<String> {
    let region = language
        .rsplit('-')
        .next()
        .filter(|r| r.len() == 2)
        .unwrap_or("US")
        .to_uppercase();
    let all: Vec<(&str, &str)> = entries.filter(|(_, c)| !c.is_empty()).collect();
    all.iter()
        .find(|(r, _)| *r == region)
        .or_else(|| all.iter().find(|(r, _)| *r == "US"))
        .map(|(_, c)| c.to_string())
}

pub(crate) fn parse_search(v: &Value, kind: LookupKind, img: &str) -> Result<Vec<Candidate>> {
    let (title_key, date_key) = match kind {
        LookupKind::Movie => ("title", "release_date"),
        _ => ("name", "first_air_date"),
    };
    // An answer without the documented result list was not read: an empty
    // list and a wrong type are different things.
    let results = v["results"].as_array().ok_or_else(|| {
        MetadataError::Parse(format!("{PROVIDER} answered without a result list"))
    })?;
    let n = results.len().max(1) as f64;
    Ok(results
        .iter()
        .enumerate()
        .take(MAX_CANDIDATES)
        .filter_map(|(i, r)| {
            Some(Candidate {
                provider: PROVIDER.into(),
                id: r["id"].as_i64()?.to_string(),
                kind,
                title: non_empty(r[title_key].as_str())?,
                year: year_of(r[date_key].as_str()),
                overview: non_empty(r["overview"].as_str()),
                image_url: image(img, r["poster_path"].as_str(), "w154"),
                subtitle: None,
                // TMDB orders by relevance and popularity; keep that order.
                provider_score: Some(1.0 - i as f64 / n),
                country: non_empty(r["origin_country"][0].as_str()),
            })
        })
        .collect())
}

fn genres(v: &Value) -> Option<Vec<String>> {
    v["genres"].as_array().map(|g| {
        g.iter()
            .filter_map(|x| non_empty(x["name"].as_str()))
            .take(MAX_GENRES)
            .collect()
    })
}

fn credits(v: &Value, include_crew: &[(&str, &str)]) -> Vec<CreditInput> {
    let mut out: Vec<CreditInput> = Vec::with_capacity(MAX_CREDITS);
    let mut add = |c: &Value, role: &str, character: Option<String>| {
        if out.len() < MAX_CREDITS
            && let Some(name) = non_empty(c["name"].as_str())
        {
            out.push(CreditInput {
                name,
                role: role.into(),
                character,
                provider: Some(PROVIDER.into()),
                external_id: c["id"].as_i64().map(|i| i.to_string()),
            });
        }
    };
    for (job, role) in include_crew {
        for c in v["credits"]["crew"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["job"].as_str() == Some(job))
        {
            add(c, role, None);
        }
    }
    for c in v["credits"]["cast"]
        .as_array()
        .into_iter()
        .flatten()
        .take(30)
    {
        add(c, "actor", non_empty(c["character"].as_str()));
    }
    out
}

/// An answer must carry a TMDB id, a positive number. An answer without one
/// is unreadable, rather than an entry without metadata.
fn answer_id(v: &Value) -> Result<String> {
    v["id"]
        .as_i64()
        .filter(|id| *id > 0)
        .map(|id| id.to_string())
        .ok_or_else(|| MetadataError::Parse(format!("{PROVIDER} answered without an id")))
}

pub(crate) fn parse_movie(v: &Value, language: &str, img: &str) -> Result<Details> {
    let id = answer_id(v)?;
    let mut ids = vec![(PROVIDER.to_string(), id.clone())];
    if let Some(imdb) = non_empty(v["imdb_id"].as_str()) {
        ids.push(("imdb".into(), imdb));
    }
    let certs = v["release_dates"]["results"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|r| {
            let region = r["iso_3166_1"].as_str().unwrap_or("");
            r["release_dates"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |d| (region, d["certification"].as_str().unwrap_or("")))
        });
    let meta = ItemMetadata {
        title: non_empty(v["title"].as_str()),
        original_title: non_empty(v["original_title"].as_str()),
        year: year_of(v["release_date"].as_str()),
        release_date: non_empty(v["release_date"].as_str()),
        overview: non_empty(v["overview"].as_str()),
        tagline: non_empty(v["tagline"].as_str()),
        rating: v["vote_average"].as_f64().filter(|r| *r > 0.0),
        content_rating: certification(certs, language),
        genres: genres(v),
        credits: credits(
            v,
            &[
                ("Director", "director"),
                ("Screenplay", "writer"),
                ("Writer", "writer"),
                ("Original Music Composer", "composer"),
            ],
        ),
        external_ids: ids,
        collection: v["belongs_to_collection"]["id"].as_i64().and_then(|id| {
            Some(ProviderCollection {
                provider: PROVIDER.into(),
                external_id: id.to_string(),
                name: non_empty(v["belongs_to_collection"]["name"].as_str())?,
            })
        }),
    };
    Ok(Details {
        provider: PROVIDER.into(),
        id,
        meta,
        poster_url: image(img, v["poster_path"].as_str(), "w780"),
        backdrop_url: image(img, v["backdrop_path"].as_str(), "w1280"),
        children: vec![],
    })
}

pub(crate) fn parse_show(v: &Value, language: &str, img: &str) -> Result<Details> {
    let id = answer_id(v)?;
    let mut ids = vec![(PROVIDER.to_string(), id.clone())];
    if let Some(imdb) = non_empty(v["external_ids"]["imdb_id"].as_str()) {
        ids.push(("imdb".into(), imdb));
    }
    if let Some(tvdb) = v["external_ids"]["tvdb_id"].as_i64() {
        ids.push(("tvdb".into(), tvdb.to_string()));
    }
    let certs = v["content_ratings"]["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            (
                r["iso_3166_1"].as_str().unwrap_or(""),
                r["rating"].as_str().unwrap_or(""),
            )
        });
    let mut credits = credits(v, &[]);
    for c in v["created_by"].as_array().into_iter().flatten() {
        // Inserting at the front is quadratic if the answer names thousands
        // of creators, so the list stops at the same budget as `credits`.
        if credits.len() >= MAX_CREDITS {
            break;
        }
        if let Some(name) = non_empty(c["name"].as_str()) {
            credits.insert(
                0,
                CreditInput {
                    name,
                    role: "creator".into(),
                    character: None,
                    provider: Some(PROVIDER.into()),
                    external_id: c["id"].as_i64().map(|i| i.to_string()),
                },
            );
        }
    }
    let meta = ItemMetadata {
        title: non_empty(v["name"].as_str()),
        original_title: non_empty(v["original_name"].as_str()),
        year: year_of(v["first_air_date"].as_str()),
        release_date: non_empty(v["first_air_date"].as_str()),
        overview: non_empty(v["overview"].as_str()),
        tagline: non_empty(v["tagline"].as_str()),
        rating: v["vote_average"].as_f64().filter(|r| *r > 0.0),
        content_rating: certification(certs, language),
        genres: genres(v),
        credits,
        external_ids: ids,
        collection: None,
    };
    let children = v["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(ChildMeta {
                season: s["season_number"].as_i64()?,
                episode: None,
                meta: ItemMetadata {
                    title: non_empty(s["name"].as_str()),
                    overview: non_empty(s["overview"].as_str()),
                    release_date: non_empty(s["air_date"].as_str()),
                    year: year_of(s["air_date"].as_str()),
                    ..Default::default()
                },
                image_url: image(img, s["poster_path"].as_str(), "w500"),
            })
        })
        .collect();
    Ok(Details {
        provider: PROVIDER.into(),
        id,
        meta,
        poster_url: image(img, v["poster_path"].as_str(), "w780"),
        backdrop_url: image(img, v["backdrop_path"].as_str(), "w1280"),
        children,
    })
}

pub(crate) fn parse_season_episodes(v: &Value, img: &str) -> Vec<ChildMeta> {
    v["episodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            Some(ChildMeta {
                season: e["season_number"].as_i64()?,
                episode: Some(e["episode_number"].as_i64()?),
                meta: ItemMetadata {
                    title: non_empty(e["name"].as_str()),
                    overview: non_empty(e["overview"].as_str()),
                    release_date: non_empty(e["air_date"].as_str()),
                    year: year_of(e["air_date"].as_str()),
                    rating: e["vote_average"].as_f64().filter(|r| *r > 0.0),
                    external_ids: e["id"]
                        .as_i64()
                        .map(|i| vec![(PROVIDER.to_string(), i.to_string())])
                        .unwrap_or_default(),
                    ..Default::default()
                },
                image_url: image(img, e["still_path"].as_str(), "w780"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MAX_TEXT;

    #[test]
    fn images_are_sized_like_automatic_artwork_and_sorted_by_votes() {
        // Shape from TMDB's documented /movie/{id}/images response.
        let v: Value = serde_json::json!({
            "id": 329865,
            "backdrops": [
                {"file_path": "/b1.jpg", "width": 3840, "height": 2160, "iso_639_1": null, "vote_average": 5.2}
            ],
            "posters": [
                {"file_path": "/p-low.jpg", "width": 2000, "height": 3000, "iso_639_1": "en", "vote_average": 4.0},
                {"file_path": "/p-top.jpg", "width": 1000, "height": 1500, "iso_639_1": "sv", "vote_average": 5.6},
                {"file_path": "", "width": 1, "height": 1}
            ]
        });
        let images = parse_images(&v, "https://image.tmdb.org/t/p");
        let urls: Vec<&str> = images.iter().map(|i| i.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://image.tmdb.org/t/p/w780/p-top.jpg",
                "https://image.tmdb.org/t/p/w780/p-low.jpg",
                "https://image.tmdb.org/t/p/w1280/b1.jpg"
            ]
        );
        assert_eq!(
            images[0].preview,
            "https://image.tmdb.org/t/p/w342/p-top.jpg"
        );
        assert_eq!(images[0].language.as_deref(), Some("sv"));
        assert_eq!(images[2].kind, "backdrop");
        assert_eq!(images[2].language, None);
    }

    #[test]
    fn movies_carry_their_collection() {
        let v = serde_json::json!({
            "id": 348, "title": "Alien", "release_date": "1979-05-25",
            "belongs_to_collection": {"id": 8091, "name": "Alien Collection", "poster_path": "/p.jpg"}
        });
        let d = parse_movie(&v, "en-US", "https://image.tmdb.org/t/p").unwrap();
        let c = d.meta.collection.unwrap();
        assert_eq!(
            (c.provider.as_str(), c.external_id.as_str(), c.name.as_str()),
            ("tmdb", "8091", "Alien Collection")
        );
        let none = parse_movie(
            &serde_json::json!({"id": 1, "belongs_to_collection": null}),
            "en-US",
            "",
        )
        .unwrap();
        assert!(none.meta.collection.is_none());
    }

    #[test]
    fn hostile_answers_are_capped_and_never_panic() {
        // 10 000 cast members, 10 000 crew entries and 10 000 genres, with
        // text far longer than any real overview.
        let cast: Vec<Value> = (0..10_000)
            .map(|i| serde_json::json!({"id": i, "name": format!("Actor {i}"), "character": "x".repeat(1000)}))
            .collect();
        let crew: Vec<Value> = (0..10_000)
            .map(|i| serde_json::json!({"id": i, "name": format!("Crew {i}"), "job": "Director"}))
            .collect();
        let genres: Vec<Value> = (0..10_000)
            .map(|i| serde_json::json!({"id": i, "name": format!("Genre {i}")}))
            .collect();
        let v = serde_json::json!({
            "id": 603,
            "title": "t".repeat(1 << 20),
            "overview": "o".repeat(1 << 20),
            "tagline": "g".repeat(1 << 20),
            "genres": genres,
            "credits": {"cast": cast, "crew": crew},
        });
        let start = std::time::Instant::now();
        let d = parse_movie(&v, "en-US", "").unwrap();
        assert!(start.elapsed().as_secs() < 2, "took {:?}", start.elapsed());
        assert_eq!(d.meta.credits.len(), MAX_CREDITS);
        assert_eq!(d.meta.genres.as_ref().unwrap().len(), MAX_GENRES);
        assert_eq!(d.meta.title.as_ref().unwrap().chars().count(), MAX_TEXT);
        assert_eq!(d.meta.overview.as_ref().unwrap().chars().count(), MAX_TEXT);
        assert_eq!(d.meta.tagline.as_ref().unwrap().chars().count(), MAX_TEXT);
        assert!(
            d.meta
                .credits
                .iter()
                .all(|c| c.name.chars().count() <= MAX_TEXT)
        );
    }

    #[test]
    fn missing_fields_and_wrong_types_are_read_or_refused() {
        // A result without an id or a title cannot be a candidate; a usable
        // one next to it still is.
        let v = serde_json::json!({"results": [
            {"title": "Dune"},
            {"id": 12, "title": 5},
            {"id": 13, "title": "Dune", "release_date": 1990, "overview": []},
            {"id": 14, "title": "Dune", "release_date": "2021-09-15"},
        ]});
        let found = parse_search(&v, LookupKind::Movie, "").unwrap();
        let ids: Vec<&str> = found.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["13", "14"]);
        assert_eq!(found[1].year, Some(2021));

        // An answer without the result list, an id-less entry and an
        // entry that is not an object were not read as a document.
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"results": "Dune"}),
            serde_json::json!(["Dune"]),
        ] {
            assert!(
                matches!(
                    parse_search(&bad, LookupKind::Movie, ""),
                    Err(MetadataError::Parse(_))
                ),
                "{bad}"
            );
        }
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"id": "603", "title": "Alien"}),
            serde_json::json!({"id": 0, "title": "Alien"}),
            serde_json::json!([{"id": 603}]),
        ] {
            assert!(
                matches!(parse_movie(&bad, "en-US", ""), Err(MetadataError::Parse(_))),
                "{bad}"
            );
            assert!(
                matches!(parse_show(&bad, "en-US", ""), Err(MetadataError::Parse(_))),
                "{bad}"
            );
        }
        // Missing and mistyped fields inside an entry are just absent.
        let d = parse_movie(
            &serde_json::json!({"id": 1, "title": 7, "year": "x", "release_date": true, "genres": 3, "credits": "no"}),
            "en-US",
            "",
        )
        .unwrap();
        assert_eq!(d.id, "1");
        assert!(d.meta.title.is_none());
        assert!(d.meta.year.is_none());
        assert!(d.meta.genres.is_none());
        assert!(d.meta.credits.is_empty());
    }
}
