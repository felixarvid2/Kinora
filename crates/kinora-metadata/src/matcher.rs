//! Matching library items to provider entries and applying the result.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kinora_core::AppPaths;
use kinora_db::{Database, MatchTarget};
use serde::Serialize;

use crate::http::Http;
use crate::musicbrainz::MusicBrainz;
use crate::normalize::{ACCEPT, score, score_show, title_similarity};
use crate::tmdb::Tmdb;
use crate::tvmaze::Tvmaze;
use crate::{
    Candidate, Details, ImageCandidate, LookupKind, MetadataError, ProviderConfig, Result, artwork,
};
use kinora_core::country::split_country;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// An image fetched by an extra provider: its URL and its bytes.
pub type FetchedImage = (String, Vec<u8>);

/// Providers beyond the built-in ones (the app's plugins), asked when the
/// built-in provider for a kind finds no match or there is none. Movies
/// and shows only: albums need the artist checked, which these do not
/// report.
pub trait ExtraProviders: Send + Sync {
    /// Candidates for a title; failures are the implementation's to log.
    fn search<'a>(
        &'a self,
        kind: LookupKind,
        title: &'a str,
        year: Option<i64>,
    ) -> BoxFuture<'a, Vec<Candidate>>;

    /// Details for a candidate `search` returned, with the poster already
    /// fetched (under the provider's own rules) when it has one.
    fn details<'a>(
        &'a self,
        provider: &'a str,
        id: &'a str,
    ) -> BoxFuture<'a, Option<(Details, Option<FetchedImage>)>>;
}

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
    /// Asked after the built-in provider; see [`ExtraProviders`].
    pub extras: Option<Arc<dyn ExtraProviders>>,
}

/// How well a candidate fits what was asked for; see [`ACCEPT`].
fn candidate_score(title: &str, year: Option<i64>, artist: Option<&str>, c: &Candidate) -> f64 {
    let mut s = match c.kind {
        LookupKind::Show => score_show(title, year, &c.title, c.year, c.country.as_deref()),
        _ => score(title, year, &c.title, c.year),
    };
    if let (Some(a), Some(credit)) = (artist, c.subtitle.as_deref()) {
        s *= title_similarity(a, credit).max(0.3);
    }
    s
}

impl Matcher {
    pub fn new(db: Database, paths: AppPaths, config: ProviderConfig) -> Result<Self> {
        let http = Http::new(Some(db.clone()))?;
        Ok(Self::with_http(http, db, paths, config))
    }

    /// Share an [`Http`] (and so its rate limiters) between matchers.
    pub fn with_http(http: Http, db: Database, paths: AppPaths, config: ProviderConfig) -> Self {
        let tmdb = config
            .tmdb_api_key
            .as_deref()
            .filter(|k| !k.trim().is_empty() && config.is_enabled("tmdb"))
            .map(|k| Tmdb::new(k, &config.language));
        Self {
            http,
            db,
            paths,
            config,
            tmdb,
            tvmaze: Tvmaze::default(),
            musicbrainz: MusicBrainz::default(),
            extras: None,
        }
    }

    /// Also ask `extras` when the built-in provider has no match.
    pub fn with_extras(mut self, extras: Arc<dyn ExtraProviders>) -> Self {
        self.extras = Some(extras);
        self
    }

    fn extras_for(&self, kind: LookupKind) -> Option<&Arc<dyn ExtraProviders>> {
        self.extras
            .as_ref()
            .filter(|_| matches!(kind, LookupKind::Movie | LookupKind::Show))
    }

    /// Ask the extra providers; the best candidate is applied when it
    /// scores as well as a built-in match must.
    async fn match_with_extras(
        &self,
        t: &MatchTarget,
        kind: LookupKind,
    ) -> Result<Option<MatchOutcome>> {
        let Some(extras) = self.extras_for(kind) else {
            return Ok(None);
        };
        let mut found = extras.search(kind, &t.title, t.year).await;
        let rank = |c: &Candidate| candidate_score(&t.title, t.year, None, c);
        found.retain(|c| rank(c) >= ACCEPT);
        found.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
        let Some(best) = found.into_iter().next() else {
            return Ok(None);
        };
        let Some((details, poster)) = extras.details(&best.provider, &best.id).await else {
            return Ok(None);
        };
        self.apply(t.id, kind, &details).await?;
        if let Some((url, bytes)) = poster {
            let poster_kind = "poster";
            if let Err(e) = self
                .store_artwork_bytes(t.id, poster_kind, &best.provider, &url, &bytes)
                .await
            {
                tracing::warn!(item_id = t.id, error = %e, "poster not saved");
            }
        }
        Ok(Some(MatchOutcome::Matched {
            provider: best.provider,
            id: best.id,
            title: details.meta.title.unwrap_or(best.title),
        }))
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
        let rank = |c: &Candidate| candidate_score(query, year, artist, c);
        // The provider may know `The Office (US)` only as `The Office`.
        if kind == LookupKind::Show
            && !found.iter().any(|c| rank(c) >= ACCEPT)
            && let Some((bare, _)) = split_country(query)
        {
            let more = match provider {
                "tmdb" => {
                    self.tmdb_ref()?
                        .search(&self.http, kind, bare, year)
                        .await?
                }
                _ => self.tvmaze.search_shows(&self.http, bare).await?,
            };
            for c in more {
                if !found.iter().any(|f| f.id == c.id) {
                    found.push(c);
                }
            }
        }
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
        self.details_via(&self.http, provider, kind, id).await
    }

    async fn details_via(
        &self,
        http: &Http,
        provider: &str,
        kind: LookupKind,
        id: &str,
    ) -> Result<Option<Details>> {
        match (provider, kind) {
            ("tmdb", LookupKind::Movie) => self.tmdb_ref()?.movie(http, id).await,
            ("tmdb", LookupKind::Show) => self.tmdb_ref()?.show(http, id).await,
            ("tvmaze", LookupKind::Show) => self.tvmaze.show(http, id).await,
            ("musicbrainz", LookupKind::Album) => self.musicbrainz.album(http, id).await,
            ("musicbrainz", LookupKind::Artist) => self.musicbrainz.artist(http, id).await,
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
    /// scores high enough, and apply it. An answer that cannot be read or
    /// never came leaves the item `unmatched` and un-attempted (never
    /// `failed`), so the next run tries it again and the other items are
    /// matched meanwhile.
    pub async fn match_item(&self, t: &MatchTarget) -> Result<MatchOutcome> {
        let outcome = self.match_item_inner(t).await;
        if matches!(
            &outcome,
            Err(MetadataError::Parse(_) | MetadataError::Status(..) | MetadataError::Timeout(_))
        ) {
            self.db.mark_unreadable_answer(t.id).await?;
        }
        outcome
    }

    async fn match_item_inner(&self, t: &MatchTarget) -> Result<MatchOutcome> {
        let Some(kind) = LookupKind::from_item_kind(&t.kind) else {
            return Ok(MatchOutcome::Skipped {
                reason: format!("{} items are not matched", t.kind),
            });
        };
        if self.provider_for(kind).is_none() {
            // Without a built-in provider the item stays as it was unless
            // an extra provider matches it.
            if let Some(outcome) = self.match_with_extras(t, kind).await? {
                return Ok(outcome);
            }
            return Ok(MatchOutcome::Skipped {
                reason: unsupported_reason(kind),
            });
        }
        // An id the item already carries (from an NFO, or an earlier match
        // whose details were lost) is used directly, without searching.
        if let Some(provider) = self.provider_for(kind)
            && let Some(id) = self.known_id(t.id, provider, kind).await?
            && let Some(details) = self.details(provider, kind, &id).await?
        {
            self.apply(t.id, kind, &details).await?;
            let title = details
                .meta
                .title
                .clone()
                .unwrap_or_else(|| t.title.clone());
            return Ok(MatchOutcome::Matched {
                provider: provider.into(),
                id,
                title,
            });
        }
        let artist = if kind == LookupKind::Album {
            t.parent_title.as_deref()
        } else {
            None
        };
        let candidates = self.search(kind, &t.title, t.year, artist).await?;
        let best = candidates
            .into_iter()
            .next()
            .filter(|c| candidate_score(&t.title, t.year, artist, c) >= ACCEPT);
        let details = match &best {
            Some(best) => self.details(&best.provider, kind, &best.id).await?,
            None => None,
        };
        let (Some(best), Some(details)) = (best, details) else {
            if let Some(outcome) = self.match_with_extras(t, kind).await? {
                return Ok(outcome);
            }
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

    /// The item's id at `provider`: stored directly, or found from an IMDb
    /// or TVDB id (as NFO files carry them).
    async fn known_id(
        &self,
        item_id: i64,
        provider: &str,
        kind: LookupKind,
    ) -> Result<Option<String>> {
        if let Some(id) = self.db.external_id(item_id, provider).await? {
            return Ok(Some(id));
        }
        for source in ["imdb", "tvdb"] {
            let Some(other) = self.db.external_id(item_id, source).await? else {
                continue;
            };
            let found = match provider {
                crate::tmdb::PROVIDER => match &self.tmdb {
                    Some(tmdb) => tmdb.find(&self.http, kind, source, &other).await?,
                    None => None,
                },
                crate::tvmaze::PROVIDER if kind == LookupKind::Show => {
                    self.tvmaze.lookup(&self.http, source, &other).await?
                }
                _ => None,
            };
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Apply a candidate the user picked (fix match). The item becomes
    /// `manual`, so automatic runs do not replace the choice.
    pub async fn apply_candidate(&self, item_id: i64, provider: &str, id: &str) -> Result<Details> {
        let t = self.db.match_target(item_id).await?;
        let kind = LookupKind::from_item_kind(&t.kind).ok_or_else(|| {
            MetadataError::Unsupported(format!("{} items are not matched", t.kind))
        })?;
        let details = self
            .details(provider, kind, id)
            .await?
            .ok_or_else(|| MetadataError::Parse(format!("{provider} has no entry {id}")))?;
        self.replace_match(item_id, kind, &details).await?;
        Ok(details)
    }

    /// Apply the match the user chose in place of the item's current one:
    /// ids and provider collections of the old match are dropped first, so
    /// a refresh follows the new choice, and the match is marked manual.
    pub async fn replace_match(&self, item_id: i64, kind: LookupKind, d: &Details) -> Result<()> {
        self.db.clear_match(item_id).await?;
        self.apply(item_id, kind, d).await?;
        self.db.mark_manual_match(item_id).await?;
        Ok(())
    }

    /// Refresh one item: fetch the entry it is already matched to again
    /// (ignoring the response cache), or match it from scratch if it has
    /// none for the current provider.
    pub async fn refresh_item(&self, item_id: i64) -> Result<MatchOutcome> {
        let t = self.db.match_target(item_id).await?;
        let Some(kind) = LookupKind::from_item_kind(&t.kind) else {
            return Ok(MatchOutcome::Skipped {
                reason: format!("{} items are not matched", t.kind),
            });
        };
        // Without a built-in provider, extra providers may still match it.
        let Some(provider) = self.provider_for(kind) else {
            return self.match_item(&t).await;
        };
        if let Some(id) = self.db.external_id(item_id, provider).await?
            && let Some(details) = self
                .details_via(&self.http.uncached(), provider, kind, &id)
                .await?
        {
            self.apply(item_id, kind, &details).await?;
            let title = details.meta.title.clone().unwrap_or(t.title);
            return Ok(MatchOutcome::Matched {
                provider: provider.into(),
                id,
                title,
            });
        }
        self.match_item(&t).await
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

    /// Every image the item's providers offer, for the artwork picker:
    /// movies and shows from TMDB and TVmaze, seasons from their show,
    /// albums from the Cover Art Archive. Only items with a stored provider
    /// id have candidates; providers that fail are skipped.
    pub async fn artwork_candidates(&self, item_id: i64) -> Result<Vec<ImageCandidate>> {
        let t = self.db.match_target(item_id).await?;
        let (owner, season) = match t.kind.as_str() {
            "season" => {
                let d = self.db.item_detail(item_id).await?;
                let Some(show) = d.ancestors.first() else {
                    return Ok(vec![]);
                };
                let number = self
                    .db
                    .numbered_children(show.id)
                    .await?
                    .into_iter()
                    .find(|c| c.id == item_id)
                    .and_then(|c| c.season_number);
                match number {
                    Some(n) => (show.id, Some(n)),
                    None => return Ok(vec![]),
                }
            }
            _ => (item_id, None),
        };
        let kind = match t.kind.as_str() {
            "movie" => LookupKind::Movie,
            "show" | "season" => LookupKind::Show,
            "album" => LookupKind::Album,
            _ => return Ok(vec![]),
        };
        let mut out = Vec::new();
        let mut take = |r: Result<Vec<ImageCandidate>>, provider: &str| match r {
            Ok(v) => out.extend(v),
            Err(e) => tracing::warn!(item_id, provider, error = %e, "artwork candidates failed"),
        };
        if let (Some(tmdb), Some(id)) = (
            &self.tmdb,
            self.db.external_id(owner, crate::tmdb::PROVIDER).await?,
        ) {
            take(tmdb.images(&self.http, kind, &id, season).await, "tmdb");
        }
        if kind == LookupKind::Show
            && let Some(id) = self.db.external_id(owner, crate::tvmaze::PROVIDER).await?
        {
            take(self.tvmaze.images(&self.http, &id, season).await, "tvmaze");
        }
        if kind == LookupKind::Album
            && let Some(id) = self
                .db
                .external_id(owner, crate::musicbrainz::PROVIDER)
                .await?
        {
            take(
                self.musicbrainz.covers(&self.http, &id).await,
                "musicbrainz",
            );
        }
        Ok(out)
    }

    /// Download one of the item's candidates and select it as the user's
    /// choice, which automatic matching and local files do not replace.
    /// Only URLs a provider offered for this item are accepted. Returns the
    /// stored path, relative to the data folder.
    pub async fn choose_artwork(&self, item_id: i64, kind: &str, url: &str) -> Result<String> {
        let candidates = self.artwork_candidates(item_id).await?;
        let Some(c) = candidates.iter().find(|c| c.kind == kind && c.url == url) else {
            return Err(MetadataError::Unsupported(format!(
                "{url} is not an image offered for item {item_id}"
            )));
        };
        let stem = format!("{item_id}-{kind}-user-{:016x}", fnv1a(url));
        let path = artwork::download_as(&self.http, &self.paths, &c.provider, url, &stem)
            .await?
            .ok_or_else(|| MetadataError::Parse(format!("{url} is gone")))?;
        self.select_user_artwork(item_id, kind, &path, url).await?;
        Ok(path)
    }

    /// Use an image file from disk as the item's artwork.
    pub async fn artwork_from_file(
        &self,
        item_id: i64,
        kind: &str,
        source: &std::path::Path,
    ) -> Result<String> {
        let source_text = source.to_string_lossy();
        let stem = format!("{item_id}-{kind}-user-{:016x}", fnv1a(&source_text));
        let path = artwork::store_file(&self.paths, source, &stem).await?;
        let url = format!("file://{source_text}");
        self.select_user_artwork(item_id, kind, &path, &url).await?;
        Ok(path)
    }

    async fn select_user_artwork(
        &self,
        item_id: i64,
        kind: &str,
        path: &str,
        url: &str,
    ) -> Result<()> {
        let previous = self.db.selected_artwork(item_id, kind).await?;
        self.db
            .set_artwork(item_id, kind, "user", path, Some(url))
            .await?;
        // An earlier choice of the user's is not kept on disk.
        if let Some(old) = previous
            .filter(|p| p.source == "user")
            .and_then(|p| p.local_path)
            .filter(|p| p != path)
        {
            let _ = tokio::fs::remove_file(self.paths.root().join(old)).await;
        }
        Ok(())
    }

    /// Undo the user's choice: the previous local, downloaded or generated
    /// image is selected again.
    pub async fn reset_artwork(&self, item_id: i64, kind: &str) -> Result<()> {
        let root = self.paths.root().to_path_buf();
        let dropped = self
            .db
            .reset_artwork(item_id, kind, |p| root.join(p).is_file())
            .await?;
        for p in dropped {
            let _ = tokio::fs::remove_file(root.join(p)).await;
        }
        Ok(())
    }

    /// Download and select an image unless the user or local files already
    /// provide one. Failures are logged, not fatal: metadata without a
    /// poster is still useful.
    async fn store_artwork(&self, item_id: i64, kind: &str, provider: &str, url: &str) {
        if !self.wants_artwork(item_id, kind, url).await {
            return;
        }
        match artwork::download(&self.http, &self.paths, provider, url, item_id, kind).await {
            Ok(Some(path)) => self.save_artwork(item_id, kind, provider, url, &path).await,
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(item_id, url = %crate::http::redact(url), error = %e, "artwork download failed")
            }
        }
    }

    /// Like the artwork [`Matcher::apply`] downloads, for an image fetched
    /// elsewhere (a plugin's poster, fetched under the plugin's own
    /// network permissions): selected unless the user or local files
    /// already provide one.
    pub async fn store_artwork_bytes(
        &self,
        item_id: i64,
        kind: &str,
        provider: &str,
        url: &str,
        bytes: &[u8],
    ) -> Result<()> {
        if !self.wants_artwork(item_id, kind, url).await {
            return Ok(());
        }
        let path =
            artwork::save_bytes(&self.paths, bytes, url, &format!("{item_id}-{kind}")).await?;
        self.save_artwork(item_id, kind, provider, url, &path).await;
        Ok(())
    }

    async fn save_artwork(&self, item_id: i64, kind: &str, provider: &str, url: &str, path: &str) {
        if let Err(e) = self
            .db
            .set_artwork(item_id, kind, provider, path, Some(url))
            .await
        {
            tracing::warn!(item_id, error = %e, "saving artwork failed");
        }
    }

    /// False when the user or local files chose this artwork, or the same
    /// image is already on disk.
    async fn wants_artwork(&self, item_id: i64, kind: &str, url: &str) -> bool {
        match self.db.selected_artwork(item_id, kind).await {
            Ok(Some(a)) if a.source == "local" || a.source == "user" => false,
            // Same image as last time and still on disk: nothing to fetch.
            Ok(Some(a))
                if a.remote_url.as_deref() == Some(url)
                    && a.local_path
                        .as_deref()
                        .is_some_and(|p| self.paths.root().join(p).is_file()) =>
            {
                false
            }
            Err(e) => {
                tracing::warn!(item_id, error = %e, "artwork lookup failed");
                false
            }
            _ => true,
        }
    }

    /// Match every pending item of a library. An item whose provider answers
    /// with an error, or not at all in time, costs that item one entry in the
    /// report and the run goes on with the other items. Stops early (leaving
    /// the rest for next time) only when the network is unreachable or a key
    /// is rejected.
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
                // A timeout, an error status or an unreadable answer says
                // nothing about the other items: this one is reported and
                // stays unmatched for the next run.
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

/// A stable hash for file names (FNV-1a, 64 bit).
pub(crate) fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}
