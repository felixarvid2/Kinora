//! TVmaze (<https://www.tvmaze.com/api>): TV metadata without an API key.
//! About 20 requests per 10 seconds per IP. Data is licensed CC BY-SA, so the
//! UI credits TVmaze wherever its data is shown.

use kinora_db::{CreditInput, ItemMetadata};
use serde_json::Value;

use crate::http::{DETAILS_TTL, Http, SEARCH_TTL, encode};
use crate::{
    Candidate, ChildMeta, Details, ImageCandidate, LookupKind, Result, non_empty, plain_text,
    year_of,
};

pub const PROVIDER: &str = "tvmaze";

pub struct Tvmaze {
    base: String,
}

impl Default for Tvmaze {
    fn default() -> Self {
        Self::new("https://api.tvmaze.com")
    }
}

impl Tvmaze {
    /// `base` is overridable for tests.
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
        }
    }

    pub async fn search_shows(&self, http: &Http, query: &str) -> Result<Vec<Candidate>> {
        let path = format!("/search/shows?q={}", encode(query));
        let Some(v) = http
            .get_json(
                PROVIDER,
                &format!("{}{path}", self.base),
                &path,
                &[],
                SEARCH_TTL,
            )
            .await?
        else {
            return Ok(vec![]);
        };
        Ok(parse_search(&v))
    }

    /// The TVmaze id for a TVDB or IMDb id (`/lookup/shows`).
    pub async fn lookup(&self, http: &Http, source: &str, id: &str) -> Result<Option<String>> {
        let param = match source {
            "tvdb" => "thetvdb",
            "imdb" => "imdb",
            _ => return Ok(None),
        };
        let path = format!("/lookup/shows?{param}={}", encode(id));
        let v = http
            .get_json(
                PROVIDER,
                &format!("{}{path}", self.base),
                &path,
                &[],
                DETAILS_TTL,
            )
            .await?;
        Ok(v.and_then(|v| v["id"].as_i64()).map(|i| i.to_string()))
    }

    async fn get(&self, http: &Http, path: &str) -> Result<Option<Value>> {
        http.get_json(
            PROVIDER,
            &format!("{}{path}", self.base),
            path,
            &[],
            DETAILS_TTL,
        )
        .await
    }

    /// Posters and backgrounds of a show, or the poster of one season.
    pub async fn images(
        &self,
        http: &Http,
        id: &str,
        season: Option<i64>,
    ) -> Result<Vec<ImageCandidate>> {
        match season {
            None => Ok(self
                .get(http, &format!("/shows/{}/images", encode(id)))
                .await?
                .map(|v| parse_images(&v))
                .unwrap_or_default()),
            Some(n) => Ok(self
                .get(http, &format!("/shows/{}/seasons", encode(id)))
                .await?
                .map(|v| parse_season_images(&v, n))
                .unwrap_or_default()),
        }
    }

    pub async fn show(&self, http: &Http, id: &str) -> Result<Option<Details>> {
        let path = format!(
            "/shows/{}?embed[]=seasons&embed[]=episodes&embed[]=cast",
            encode(id)
        );
        let v = http
            .get_json(
                PROVIDER,
                &format!("{}{path}", self.base),
                &path,
                &[],
                DETAILS_TTL,
            )
            .await?;
        Ok(v.as_ref().map(parse_show))
    }
}

/// Full-size image, for artwork that is stored.
fn image(v: &Value) -> Option<String> {
    non_empty(v["image"]["original"].as_str()).or_else(|| non_empty(v["image"]["medium"].as_str()))
}

/// Small image (about 210×295), for search results.
fn thumbnail(v: &Value) -> Option<String> {
    non_empty(v["image"]["medium"].as_str()).or_else(|| image(v))
}

fn summary(v: &Value) -> Option<String> {
    v["summary"]
        .as_str()
        .map(plain_text)
        .filter(|s| !s.is_empty())
}

pub(crate) fn parse_search(v: &Value) -> Vec<Candidate> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let s = &r["show"];
            Some(Candidate {
                provider: PROVIDER.into(),
                id: s["id"].as_i64()?.to_string(),
                kind: LookupKind::Show,
                title: s["name"].as_str()?.to_string(),
                year: year_of(s["premiered"].as_str()),
                overview: summary(s),
                image_url: thumbnail(s),
                subtitle: non_empty(s["network"]["name"].as_str())
                    .or_else(|| non_empty(s["webChannel"]["name"].as_str())),
                provider_score: r["score"].as_f64(),
            })
        })
        .collect()
}

pub(crate) fn parse_show(v: &Value) -> Details {
    let mut ids = vec![(
        PROVIDER.to_string(),
        v["id"].as_i64().unwrap_or_default().to_string(),
    )];
    if let Some(imdb) = non_empty(v["externals"]["imdb"].as_str()) {
        ids.push(("imdb".into(), imdb));
    }
    if let Some(tvdb) = v["externals"]["thetvdb"].as_i64() {
        ids.push(("tvdb".into(), tvdb.to_string()));
    }
    let credits = v["_embedded"]["cast"]
        .as_array()
        .into_iter()
        .flatten()
        .take(30)
        .filter_map(|c| {
            Some(CreditInput {
                name: c["person"]["name"].as_str()?.to_string(),
                role: "actor".into(),
                character: non_empty(c["character"]["name"].as_str()),
                provider: Some(PROVIDER.into()),
                external_id: c["person"]["id"].as_i64().map(|i| i.to_string()),
            })
        })
        .collect();
    let meta = ItemMetadata {
        title: non_empty(v["name"].as_str()),
        year: year_of(v["premiered"].as_str()),
        release_date: non_empty(v["premiered"].as_str()),
        overview: summary(v),
        rating: v["rating"]["average"].as_f64(),
        genres: v["genres"].as_array().map(|g| {
            g.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        }),
        credits,
        external_ids: ids,
        ..Default::default()
    };
    let mut children = Vec::new();
    for s in v["_embedded"]["seasons"].as_array().into_iter().flatten() {
        let Some(number) = s["number"].as_i64() else {
            continue;
        };
        children.push(ChildMeta {
            season: number,
            episode: None,
            meta: ItemMetadata {
                // Keep "Season N" unless the season has a real name.
                title: non_empty(s["name"].as_str()),
                overview: summary(s),
                release_date: non_empty(s["premiereDate"].as_str()),
                year: year_of(s["premiereDate"].as_str()),
                ..Default::default()
            },
            image_url: image(s),
        });
    }
    for e in v["_embedded"]["episodes"].as_array().into_iter().flatten() {
        let (Some(season), Some(number)) = (e["season"].as_i64(), e["number"].as_i64()) else {
            continue;
        };
        children.push(ChildMeta {
            season,
            episode: Some(number),
            meta: ItemMetadata {
                title: non_empty(e["name"].as_str()),
                overview: summary(e),
                release_date: non_empty(e["airdate"].as_str()),
                year: year_of(e["airdate"].as_str()),
                rating: e["rating"]["average"].as_f64(),
                external_ids: e["id"]
                    .as_i64()
                    .map(|i| vec![(PROVIDER.to_string(), i.to_string())])
                    .unwrap_or_default(),
                ..Default::default()
            },
            image_url: image(e),
        });
    }
    Details {
        provider: PROVIDER.into(),
        id: v["id"].as_i64().unwrap_or_default().to_string(),
        meta,
        poster_url: image(v),
        backdrop_url: None,
        children,
    }
}

/// `/shows/{id}/images`: posters and backgrounds (banners are not used).
pub(crate) fn parse_images(v: &Value) -> Vec<ImageCandidate> {
    let mut out: Vec<(bool, ImageCandidate)> = Vec::new();
    for e in v.as_array().into_iter().flatten() {
        let kind = match e["type"].as_str() {
            Some("poster") => "poster",
            Some("background") => "backdrop",
            _ => continue,
        };
        let original = &e["resolutions"]["original"];
        let Some(url) = non_empty(original["url"].as_str()) else {
            continue;
        };
        let preview =
            non_empty(e["resolutions"]["medium"]["url"].as_str()).unwrap_or_else(|| url.clone());
        out.push((
            e["main"].as_bool().unwrap_or(false),
            ImageCandidate {
                provider: PROVIDER.into(),
                kind: kind.into(),
                url,
                preview,
                width: original["width"].as_i64(),
                height: original["height"].as_i64(),
                language: None,
            },
        ));
    }
    // The show's main images first.
    out.sort_by_key(|(main, _)| !main);
    out.into_iter().map(|(_, c)| c).collect()
}

/// `/shows/{id}/seasons`: the poster of season `number`.
pub(crate) fn parse_season_images(v: &Value, number: i64) -> Vec<ImageCandidate> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["number"].as_i64() == Some(number))
        .filter_map(|s| {
            let url = non_empty(s["image"]["original"].as_str())?;
            Some(ImageCandidate {
                provider: PROVIDER.into(),
                kind: "poster".into(),
                preview: non_empty(s["image"]["medium"].as_str()).unwrap_or_else(|| url.clone()),
                url,
                width: None,
                height: None,
                language: None,
            })
        })
        .collect()
}
