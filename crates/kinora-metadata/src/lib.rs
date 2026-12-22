//! Online metadata for Kinora.
//!
//! Providers turn a title (and year, or artist) into candidates and a chosen
//! candidate into [`Details`]: item metadata, artwork URLs and, for shows,
//! per-season and per-episode data. The [`matcher`] applies them to library
//! items. Every network call goes through [`http::Http`], which rate-limits
//! per service and caches responses in the library database, so rescans and
//! refreshes do not hit the services again.
//!
//! | Provider | Used for | Key |
//! | --- | --- | --- |
//! | TMDB | movies, TV | user-supplied (v3 key or v4 read token) |
//! | TVmaze | TV (when no TMDB key) | none |
//! | MusicBrainz + Cover Art Archive | albums, artists | none |

pub mod artwork;
pub mod http;
pub mod matcher;
pub mod musicbrainz;
pub mod normalize;
pub mod tmdb;
pub mod tvmaze;

use kinora_db::ItemMetadata;
use serde::{Deserialize, Serialize};

pub use matcher::{BoxFuture, ExtraProviders, FetchedImage, MatchOutcome, MatchReport, Matcher};

#[derive(Debug, thiserror::Error)]
pub enum MetadataError {
    #[error("network error: {0}")]
    Network(String),
    /// The service accepted the request but did not answer before the
    /// request timeout. One slow answer says nothing about the network or
    /// the item, so it does not stop a matching run.
    #[error("{0} did not answer in time")]
    Timeout(String),
    #[error("{0} rejected the API key")]
    Unauthorized(String),
    #[error("{0} answered with HTTP {1}")]
    Status(String, u16),
    #[error("unexpected response: {0}")]
    Parse(String),
    #[error("{0}")]
    Unsupported(String),
    #[error(transparent)]
    Db(#[from] kinora_db::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<serde_json::Error> for MetadataError {
    fn from(e: serde_json::Error) -> Self {
        Self::Parse(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, MetadataError>;

/// What is being looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookupKind {
    Movie,
    Show,
    Album,
    Artist,
}

impl LookupKind {
    pub fn from_item_kind(kind: &str) -> Option<Self> {
        match kind {
            "movie" => Some(Self::Movie),
            "show" => Some(Self::Show),
            "album" => Some(Self::Album),
            "artist" => Some(Self::Artist),
            _ => None,
        }
    }
}

/// A search result a user (or the matcher) can choose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub provider: String,
    pub id: String,
    pub kind: LookupKind,
    pub title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub image_url: Option<String>,
    /// The artist, for albums; disambiguation for artists.
    pub subtitle: Option<String>,
    /// The provider's own relevance (0–1 where known), used to break ties.
    pub provider_score: Option<f64>,
    /// Where a show is from (ISO 3166, `US`), to tell `The Office (US)` and
    /// `(UK)` apart: providers give both the same title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

/// An image a provider offers for an item, for the artwork picker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageCandidate {
    pub provider: String,
    /// `poster`, `backdrop` or `cover`.
    pub kind: String,
    /// The image that is downloaded when chosen.
    pub url: String,
    /// A smaller rendition for the picker.
    pub preview: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// ISO 639-1, when the image has text in a language.
    pub language: Option<String>,
}

/// Season or episode metadata from a show lookup.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChildMeta {
    pub season: i64,
    /// `None` for a season.
    pub episode: Option<i64>,
    pub meta: ItemMetadata,
    pub image_url: Option<String>,
}

/// Everything a provider knows about one item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub provider: String,
    pub id: String,
    pub meta: ItemMetadata,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub children: Vec<ChildMeta>,
}

/// Which providers to use, from the app settings.
#[derive(Debug, Clone, Default)]
pub struct ProviderConfig {
    pub tmdb_api_key: Option<String>,
    /// BCP 47, e.g. "sv-SE". TMDB returns localised titles and overviews.
    pub language: String,
    /// Provider names the user enabled; empty means all.
    pub enabled: Vec<String>,
}

impl ProviderConfig {
    pub fn is_enabled(&self, provider: &str) -> bool {
        self.enabled.is_empty() || self.enabled.iter().any(|p| p == provider)
    }
}

/// The most credits kept for one item. A film or a show has a few dozen (the
/// cast TMDB lists plus its crew), an album its artist; anything past this is
/// dropped, so a hostile answer cannot grow `credits` (or the database behind
/// it) without end.
pub const MAX_CREDITS: usize = 100;
/// The most genres kept for one item. TMDB and TVmaze list at most a dozen;
/// MusicBrainz keeps its five best.
pub const MAX_GENRES: usize = 20;
/// The most search results taken from one answer, so the "Fix match" list and
/// an automatic run stay bounded.
pub const MAX_CANDIDATES: usize = 100;
/// The longest text kept for one field, in characters: a title, an overview, a
/// tagline, a name. Providers' longest overviews are a few kilobytes; the rest
/// is cut before it is copied, so a hostile answer is never held whole.
pub const MAX_TEXT: usize = 4_096;

/// `s` trimmed and cut at [`MAX_TEXT`] characters.
pub(crate) fn text(s: &str) -> String {
    s.trim().chars().take(MAX_TEXT).collect()
}

/// Strip HTML tags and decode the few entities providers use (TVmaze
/// summaries are HTML). The result is trimmed and cut at [`MAX_TEXT`].
pub fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(MAX_TEXT));
    let mut in_tag = false;
    let mut kept = 0;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            // A hostile summary is cut where it would grow past the cap, so
            // the whole of it is never held.
            _ if kept < MAX_TEXT => {
                out.push(c);
                kept += 1;
            }
            _ => break,
        }
    }
    text(
        &out.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&nbsp;", " "),
    )
}

/// "1999-03-31" → 1999.
pub fn year_of(date: Option<&str>) -> Option<i64> {
    date.and_then(|d| d.get(..4))
        .and_then(|y| y.parse().ok())
        .filter(|y| *y > 1800)
}

/// Empty strings become `None`; others are trimmed and cut at [`MAX_TEXT`].
pub(crate) fn non_empty(s: Option<&str>) -> Option<String> {
    s.map(text).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html() {
        assert_eq!(
            plain_text("<p><b>Northern Lights</b> is a drama &amp; comedy.</p>"),
            "Northern Lights is a drama & comedy."
        );
    }

    #[test]
    fn years() {
        assert_eq!(year_of(Some("1999-03-31")), Some(1999));
        assert_eq!(year_of(Some("")), None);
        assert_eq!(year_of(None), None);
    }

    #[test]
    fn long_text_is_cut_at_the_cap() {
        let long = "ö".repeat(MAX_TEXT * 2);
        assert_eq!(non_empty(Some(&long)).unwrap().chars().count(), MAX_TEXT);
        assert_eq!(
            plain_text(&format!("<p>{long}</p>")).chars().count(),
            MAX_TEXT
        );
        assert_eq!(
            plain_text(&"<i>x</i>".repeat(MAX_TEXT * 2)).chars().count(),
            MAX_TEXT
        );
        // Hostile text stays linear: a 4 MB summary is read in bounded time.
        let start = std::time::Instant::now();
        let stripped = plain_text(&"<p>text</p>".repeat(400_000));
        assert!(stripped.chars().count() <= MAX_TEXT);
        assert!(start.elapsed().as_secs() < 2, "took {:?}", start.elapsed());
    }
}
