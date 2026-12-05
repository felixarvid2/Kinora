//! The Movie Database (<https://developer.themoviedb.org>): movies and TV.
//!
//! Each user supplies their own key: either a v3 API key (sent as the
//! `api_key` query parameter) or a v4 read access token (sent as a bearer
//! token). Kinora must show "This product uses the TMDB API but is not
//! endorsed or certified by TMDB." (Settings → About).

use kinora_db::{CreditInput, ItemMetadata};
use serde_json::Value;

use crate::http::{DETAILS_TTL, Http, SEARCH_TTL, encode};
use crate::{Candidate, ChildMeta, Details, LookupKind, Result, non_empty, year_of};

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
        Ok(parse_search(&v, kind, &self.image_base))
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

    pub async fn movie(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!(
            "/movie/{}?append_to_response=credits,release_dates",
            encode(id)
        );
        Ok(self
            .get(http, &path, DETAILS_TTL)
            .await?
            .as_ref()
            .map(|v| parse_movie(v, &self.language, &self.image_base)))
    }

    pub async fn show(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!(
            "/tv/{}?append_to_response=credits,external_ids,content_ratings",
            encode(id)
        );
        let Some(v) = self.get(http, &path, DETAILS_TTL).await? else {
            return Ok(None);
        };
        let mut details = parse_show(&v, &self.language, &self.image_base);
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

pub(crate) fn parse_search(v: &Value, kind: LookupKind, img: &str) -> Vec<Candidate> {
    let (title_key, date_key) = match kind {
        LookupKind::Movie => ("title", "release_date"),
        _ => ("name", "first_air_date"),
    };
    let results = v["results"].as_array().cloned().unwrap_or_default();
    let n = results.len().max(1) as f64;
    results
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            Some(Candidate {
                provider: PROVIDER.into(),
                id: r["id"].as_i64()?.to_string(),
                kind,
                title: r[title_key].as_str()?.to_string(),
                year: year_of(r[date_key].as_str()),
                overview: non_empty(r["overview"].as_str()),
                image_url: image(img, r["poster_path"].as_str(), "w154"),
                subtitle: None,
                // TMDB orders by relevance and popularity; keep that order.
                provider_score: Some(1.0 - i as f64 / n),
            })
        })
        .collect()
}

fn genres(v: &Value) -> Option<Vec<String>> {
    v["genres"].as_array().map(|g| {
        g.iter()
            .filter_map(|x| x["name"].as_str().map(String::from))
            .collect()
    })
}

fn credits(v: &Value, include_crew: &[(&str, &str)]) -> Vec<CreditInput> {
    let mut out: Vec<CreditInput> = Vec::new();
    for (job, role) in include_crew {
        for c in v["credits"]["crew"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["job"].as_str() == Some(job))
        {
            if let Some(name) = c["name"].as_str() {
                out.push(CreditInput {
                    name: name.into(),
                    role: (*role).into(),
                    character: None,
                    provider: Some(PROVIDER.into()),
                    external_id: c["id"].as_i64().map(|i| i.to_string()),
                });
            }
        }
    }
    for c in v["credits"]["cast"]
        .as_array()
        .into_iter()
        .flatten()
        .take(30)
    {
        if let Some(name) = c["name"].as_str() {
            out.push(CreditInput {
                name: name.into(),
                role: "actor".into(),
                character: non_empty(c["character"].as_str()),
                provider: Some(PROVIDER.into()),
                external_id: c["id"].as_i64().map(|i| i.to_string()),
            });
        }
    }
    out
}

pub(crate) fn parse_movie(v: &Value, language: &str, img: &str) -> Details {
    let id = v["id"].as_i64().unwrap_or_default().to_string();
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
    };
    Details {
        provider: PROVIDER.into(),
        id,
        meta,
        poster_url: image(img, v["poster_path"].as_str(), "w780"),
        backdrop_url: image(img, v["backdrop_path"].as_str(), "w1280"),
        children: vec![],
    }
}

pub(crate) fn parse_show(v: &Value, language: &str, img: &str) -> Details {
    let id = v["id"].as_i64().unwrap_or_default().to_string();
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
        if let Some(name) = c["name"].as_str() {
            credits.insert(
                0,
                CreditInput {
                    name: name.into(),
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
    Details {
        provider: PROVIDER.into(),
        id,
        meta,
        poster_url: image(img, v["poster_path"].as_str(), "w780"),
        backdrop_url: image(img, v["backdrop_path"].as_str(), "w1280"),
        children,
    }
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
