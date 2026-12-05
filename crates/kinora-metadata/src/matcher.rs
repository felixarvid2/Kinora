//! Matching library items to provider entries and applying the result.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use kinora_core::AppPaths;
use kinora_db::{Database, MatchTarget};
use serde::Serialize;

use crate::http::Http;
use crate::musicbrainz::MusicBrainz;
use crate::normalize::{ACCEPT, score, title_similarity};
use crate::tmdb::Tmdb;
use crate::tvmaze::Tvmaze;
use crate::{Candidate, Details, LookupKind, MetadataError, ProviderConfig, Result, artwork};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MatchOutcome {
    Matched {
        provider: String,
        id: String,
        title: String,
    },
    /// No candidate was good enough; the item is marked `failed`.
    NoMatch,
    /// No provider can look this up (e.g. movies without a TMDB key).
    Skipped { reason: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchReport {
    pub library_id: i64,
    pub matched: usize,
    pub no_match: usize,
    pub skipped: usize,
    /// (item title, error)
    pub errors: Vec<(String, String)>,
    pub cancelled: bool,
    /// The run stopped early because the network is down or a key was
    /// rejected; remaining items stay unmatched and are tried next time.
    pub stopped: Option<String>,
}

pub struct Matcher {
    pub http: Http,
    pub db: Database,
    pub paths: AppPaths,
    pub config: ProviderConfig,
    pub tmdb: Option<Tmdb>,
    pub tvmaze: Tvmaze,
    pub musicbrainz: MusicBrainz,
}

impl Matcher {
    pub fn new(db: Database, paths: AppPaths, config: ProviderConfig) -> Result<Self> {
        let tmdb = config
            .tmdb_api_key
            .as_deref()
            .filter(|k| !k.trim().is_empty() && config.is_enabled("tmdb"))
            .map(|k| Tmdb::new(k, &config.language));
        Ok(Self {
            http: Http::new(Some(db.clone()))?,
            db,
            paths,
            config,
            tmdb,
            tvmaze: Tvmaze::default(),
            musicbrainz: MusicBrainz::default(),
        })
    }

    /// Which provider looks up `kind`, given the configuration.
    pub fn provider_for(&self, kind: LookupKind) -> Option<&'static str> {
        match kind {
            LookupKind::Movie => self.tmdb.as_ref().map(|_| crate::tmdb::PROVIDER),
            LookupKind::Show => self
                .tmdb
                .as_ref()
                .map(|_| crate::tmdb::PROVIDER)
                .or_else(|| {
                    self.config
                        .is_enabled("tvmaze")
                        .then_some(crate::tvmaze::PROVIDER)
                }),
            LookupKind::Album | LookupKind::Artist => self
                .config
                .is_enabled("musicbrainz")
                .then_some(crate::musicbrainz::PROVIDER),
        }
    }

    /// Search for candidates, best first. `artist` narrows album searches.
    pub async fn search(
        &self,
        kind: LookupKind,
        query: &str,
        year: Option<i64>,
        artist: Option<&str>,
    ) -> Result<Vec<Candidate>> {
        let provider = self
            .provider_for(kind)
            .ok_or_else(|| MetadataError::Unsupported(unsupported_reason(kind)))?;
        let mut found = match (provider, kind) {
            ("tmdb", _) => {
                let tmdb = self.tmdb.as_ref().expect("provider_for checked the key");
                let mut r = tmdb.search(&self.http, kind, query, year).await?;
                // A wrong year in the file name should not hide the right film.
                if r.is_empty() && year.is_some() {
                    r = tmdb.search(&self.http, kind, query, None).await?;
                }
                r
            }
            ("tvmaze", _) => self.tvmaze.search_shows(&self.http, query).await?,
            (_, LookupKind::Album) => {
                self.musicbrainz
                    .search_albums(&self.http, query, artist)
                    .await?
            }
            _ => self.musicbrainz.search_artists(&self.http, query).await?,
        };
        let rank = |c: &Candidate| {
            let mut s = score(query, year, &c.title, c.year);
            if let (Some(a), Some(credit)) = (artist, c.subtitle.as_deref()) {
                s *= title_similarity(a, credit).max(0.3);
            }
            s
        };
        found.sort_by(|a, b| {
            rank(b).total_cmp(&rank(a)).then(
                b.provider_score
                    .unwrap_or(0.0)
                    .total_cmp(&a.provider_score.unwrap_or(0.0)),
            )
        });
        Ok(found)
    }

    /// Fetch full details for a candidate.
    pub async fn details(
        &self,
        provider: &str,
        kind: LookupKind,
        id: &str,
    ) -> Result<Option<Details>> {
        match (provider, kind) {
            ("tmdb", LookupKind::Movie) => self.tmdb_ref()?.movie(&self.http, id).await,
            ("tmdb", LookupKind::Show) => self.tmdb_ref()?.show(&self.http, id).await,
            ("tvmaze", LookupKind::Show) => self.tvmaze.show(&self.http, id).await,
            ("musicbrainz", LookupKind::Album) => self.musicbrainz.album(&self.http, id).await,
            ("musicbrainz", LookupKind::Artist) => self.musicbrainz.artist(&self.http, id).await,
            _ => Err(MetadataError::Unsupported(format!(
                "{provider} does not provide {kind:?} metadata"
            ))),
        }
    }

    fn tmdb_ref(&self) -> Result<&Tmdb> {
        self.tmdb.as_ref().ok_or_else(|| {
            MetadataError::Unsupported("a TMDB API key is needed (Settings → Metadata)".into())
        })
    }

    /// Match one item automatically: search, pick the best candidate if it
    /// scores high enough, and apply it.
    pub async fn match_item(&self, t: &MatchTarget) -> Result<MatchOutcome> {
        let Some(kind) = LookupKind::from_item_kind(&t.kind) else {
            return Ok(MatchOutcome::Skipped {
                reason: format!("{} items are not matched", t.kind),
            });
        };
        if self.provider_for(kind).is_none() {
            return Ok(MatchOutcome::Skipped {
                reason: unsupported_reason(kind),
            });
        }
        let artist = if kind == LookupKind::Album {
            t.parent_title.as_deref()
        } else {
            None
        };
        let candidates = self.search(kind, &t.title, t.year, artist).await?;
        let best = candidates.into_iter().next().filter(|c| {
            let mut s = score(&t.title, t.year, &c.title, c.year);
            if let (Some(a), Some(credit)) = (artist, c.subtitle.as_deref()) {
                s *= title_similarity(a, credit).max(0.3);
            }
            s >= ACCEPT
        });
        let Some(best) = best else {
            self.db.mark_match_attempt(t.id, "failed").await?;
            return Ok(MatchOutcome::NoMatch);
        };
        let Some(details) = self.details(&best.provider, kind, &best.id).await? else {
            self.db.mark_match_attempt(t.id, "failed").await?;
            return Ok(MatchOutcome::NoMatch);
        };
        self.apply(t.id, kind, &details).await?;
        Ok(MatchOutcome::Matched {
            provider: best.provider,
            id: best.id,
            title: best.title,
        })
    }

    /// Apply details to an item (and, for shows, to its seasons and
    /// episodes), including artwork.
    pub async fn apply(&self, item_id: i64, kind: LookupKind, d: &Details) -> Result<()> {
        self.db.apply_metadata(item_id, &d.meta, true).await?;
        let poster_kind = if kind == LookupKind::Album {
            "cover"
        } else {
            "poster"
        };
        if let Some(url) = &d.poster_url {
            self.store_artwork(item_id, poster_kind, &d.provider, url)
                .await;
        }
        if let Some(url) = &d.backdrop_url {
            self.store_artwork(item_id, "backdrop", &d.provider, url)
                .await;
        }
        if kind == LookupKind::Show && !d.children.is_empty() {
            let children = self.db.numbered_children(item_id).await?;
            let mut seasons = HashMap::new();
            let mut episodes = HashMap::new();
            for c in children {
                match c.kind.as_str() {
                    "season" => {
                        seasons.insert(c.season_number.unwrap_or(1), c.id);
                    }
                    _ => {
                        episodes.insert(
                            (c.season_number.unwrap_or(1), c.episode_number.unwrap_or(0)),
                            c.id,
                        );
                    }
                }
            }
            for child in &d.children {
                let id = match child.episode {
                    None => seasons.get(&child.season),
                    Some(e) => episodes.get(&(child.season, e)),
                };
                let Some(&id) = id else { continue };
                let mut meta = child.meta.clone();
                // Generic season names add nothing over the local "Season N".
                if child.episode.is_none()
                    && meta.title.as_deref().is_some_and(|t| {
                        t.eq_ignore_ascii_case(&format!("Season {}", child.season))
                    })
                {
                    meta.title = None;
                }
                self.db.apply_metadata(id, &meta, true).await?;
                if let Some(url) = &child.image_url {
                    let art = if child.episode.is_some() {
                        "thumb"
                    } else {
                        "poster"
                    };
                    self.store_artwork(id, art, &d.provider, url).await;
                }
            }
        }
        Ok(())
    }

    /// Download and select an image unless the user or local files already
    /// provide one. Failures are logged, not fatal: metadata without a
    /// poster is still useful.
    async fn store_artwork(&self, item_id: i64, kind: &str, provider: &str, url: &str) {
        match self.db.selected_artwork(item_id, kind).await {
            Ok(Some(a)) if a.source == "local" || a.source == "user" => return,
            // Same image as last time and still on disk: nothing to fetch.
            Ok(Some(a))
                if a.remote_url.as_deref() == Some(url)
                    && a.local_path
                        .as_deref()
                        .is_some_and(|p| self.paths.root().join(p).is_file()) =>
            {
                return;
            }
            Err(e) => {
                tracing::warn!(item_id, error = %e, "artwork lookup failed");
                return;
            }
            _ => {}
        }
        match artwork::download(&self.http, &self.paths, provider, url, item_id, kind).await {
            Ok(Some(path)) => {
                if let Err(e) = self
                    .db
                    .set_artwork(item_id, kind, provider, &path, Some(url))
                    .await
                {
                    tracing::warn!(item_id, error = %e, "saving artwork failed");
                }
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(item_id, url = %crate::http::redact(url), error = %e, "artwork download failed")
            }
        }
    }

    /// Match every pending item of a library. Stops early (leaving the rest
    /// for next time) when the network is unreachable or a key is rejected.
    pub async fn match_library(
        &self,
        library_id: i64,
        retry: bool,
        cancel: &AtomicBool,
        progress: &(dyn Fn(usize, usize, &str) + Sync),
    ) -> Result<MatchReport> {
        let targets = self.db.match_targets(library_id, retry).await?;
        let mut report = MatchReport {
            library_id,
            ..Default::default()
        };
        let total = targets.len();
        for (i, t) in targets.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                report.cancelled = true;
                break;
            }
            progress(i, total, &t.title);
            match self.match_item(t).await {
                Ok(MatchOutcome::Matched { .. }) => report.matched += 1,
                Ok(MatchOutcome::NoMatch) => report.no_match += 1,
                Ok(MatchOutcome::Skipped { .. }) => report.skipped += 1,
                Err(e @ (MetadataError::Network(_) | MetadataError::Unauthorized(_))) => {
                    tracing::warn!(error = %e, "metadata matching stopped");
                    report.stopped = Some(e.to_string());
                    break;
                }
                Err(e) => {
                    tracing::warn!(item = %t.title, error = %e, "matching failed");
                    report.errors.push((t.title.clone(), e.to_string()));
                }
            }
        }
        progress(total, total, "");
        Ok(report)
    }
}

fn unsupported_reason(kind: LookupKind) -> String {
    match kind {
        LookupKind::Movie => "movie metadata needs a TMDB API key (Settings → Metadata)".into(),
        LookupKind::Show => "no TV provider is enabled".into(),
        _ => "MusicBrainz is disabled".into(),
    }
}
