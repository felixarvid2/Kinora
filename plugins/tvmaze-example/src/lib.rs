//! An example metadata plugin: TV show search on TVmaze.
//!
//! It shows the whole plugin surface: the query comes in, the plugin asks
//! the host to fetch a URL (allowed only because the user granted
//! `api.tvmaze.com` at install), parses the JSON and returns candidates.
//! TVmaze asks for at most 20 calls per 10 seconds; one search is one call.

wit_bindgen::generate!({
    path: "../../crates/kinora-plugins/wit",
    world: "metadata-provider",
});

use exports::kinora::plugin::metadata::Guest;
use kinora::plugin::host::{self, Level};
use kinora::plugin::types::{Candidate, MediaKind, SearchQuery};
use serde::Deserialize;

#[derive(Deserialize)]
struct Hit {
    show: Show,
}

#[derive(Deserialize)]
struct Show {
    id: u64,
    name: String,
    premiered: Option<String>,
    summary: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    image: Option<Image>,
}

#[derive(Deserialize)]
struct Image {
    medium: Option<String>,
    original: Option<String>,
}

/// Percent-encode a query string value.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// TVmaze summaries are HTML; keep the text.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'")
}

struct Plugin;

impl Guest for Plugin {
    fn search(query: SearchQuery) -> Result<Vec<Candidate>, String> {
        if query.kind != MediaKind::Show {
            return Ok(Vec::new());
        }
        let url = format!(
            "https://api.tvmaze.com/search/shows?q={}",
            encode(&query.title)
        );
        host::log(Level::Debug, &format!("searching TVmaze for {}", query.title));
        let response = host::http_get(&url)?;
        if response.status != 200 {
            return Err(format!("TVmaze answered {}", response.status));
        }
        let hits: Vec<Hit> =
            serde_json::from_slice(&response.body).map_err(|e| format!("unexpected answer: {e}"))?;
        Ok(hits
            .into_iter()
            .map(|h| {
                let s = h.show;
                Candidate {
                    id: s.id.to_string(),
                    title: s.name,
                    year: s
                        .premiered
                        .as_deref()
                        .and_then(|d| d.get(..4))
                        .and_then(|y| y.parse().ok()),
                    overview: s.summary.as_deref().map(strip_tags),
                    poster_url: s.image.and_then(|i| i.original.or(i.medium)),
                    genres: s.genres,
                }
            })
            .collect())
    }
}

export!(Plugin);
