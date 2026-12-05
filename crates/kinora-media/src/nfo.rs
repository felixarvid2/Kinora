//! Kodi-style NFO files: `movie.nfo`, `<file>.nfo`, `tvshow.nfo` and
//! episode NFOs. Many libraries curated with Kodi, Jellyfin, Emby or
//! tinyMediaManager carry them, and they are the user's own metadata.
//!
//! Two forms exist: XML (`<movie>`, `<tvshow>`, `<episodedetails>`), and a
//! plain text file holding a provider URL such as
//! `https://www.themoviedb.org/movie/603`. Both are understood; anything
//! else is ignored.

use quick_xml::Reader;
use quick_xml::events::Event;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NfoKind {
    Movie,
    Show,
    Episode,
    /// A URL-only NFO, or a root element we do not know.
    #[default]
    Other,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NfoActor {
    pub name: String,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Nfo {
    pub kind: NfoKind,
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub plot: Option<String>,
    pub tagline: Option<String>,
    pub rating: Option<f64>,
    pub content_rating: Option<String>,
    pub premiered: Option<String>,
    pub genres: Vec<String>,
    /// (provider, id): `tmdb`, `imdb`, `tvdb`, `tvmaze`, `musicbrainz`…
    pub ids: Vec<(String, String)>,
    pub directors: Vec<String>,
    pub writers: Vec<String>,
    pub actors: Vec<NfoActor>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    /// The movie set (Kodi `<set><name>…</name></set>` or `<set>…</set>`).
    pub set: Option<String>,
}

impl Nfo {
    pub fn id(&self, provider: &str) -> Option<&str> {
        self.ids
            .iter()
            .find(|(p, _)| p == provider)
            .map(|(_, id)| id.as_str())
    }

    fn add_id(&mut self, provider: &str, id: &str) {
        let id = id.trim();
        if id.is_empty() || id == "0" || self.id(provider).is_some() {
            return;
        }
        self.ids.push((provider.to_string(), id.to_string()));
    }

    pub fn is_empty(&self) -> bool {
        self == &Nfo {
            kind: self.kind,
            ..Default::default()
        }
    }
}

/// Provider ids found in free text (URL NFOs, or URLs after the XML).
fn ids_from_text(text: &str, nfo: &mut Nfo) {
    for word in text.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"') {
        let w = word.trim_end_matches('/');
        let after = |marker: &str| {
            w.find(marker).map(|i| {
                w[i + marker.len()..]
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
        };
        if let Some(id) = after("themoviedb.org/movie/").or_else(|| after("themoviedb.org/tv/")) {
            let digits: String = id.chars().take_while(|c| c.is_ascii_digit()).collect();
            nfo.add_id("tmdb", &digits);
        }
        if let Some(id) = after("imdb.com/title/") {
            nfo.add_id("imdb", &id);
        }
        if let Some(id) = after("tvmaze.com/shows/") {
            let digits: String = id.chars().take_while(|c| c.is_ascii_digit()).collect();
            nfo.add_id("tvmaze", &digits);
        }
        if let Some(id) =
            after("thetvdb.com/?tab=series&id=").or_else(|| after("thetvdb.com/series/"))
        {
            nfo.add_id("tvdb", &id);
        }
        if let Some(id) = after("musicbrainz.org/release-group/") {
            nfo.add_id("musicbrainz", &id);
        }
    }
}

fn clean(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Parse an NFO. Never fails: unreadable parts are skipped.
pub fn parse(text: &str) -> Nfo {
    let text = text.trim_start_matches('\u{feff}');
    let mut nfo = Nfo::default();
    if !text.trim_start().starts_with('<') {
        ids_from_text(text, &mut nfo);
        return nfo;
    }
    let mut reader = Reader::from_str(text);
    // No trimming: text around an entity (`a &amp; b`) arrives in pieces.
    reader.config_mut().trim_text(false);
    // Element path below the root, e.g. ["actor", "name"].
    let mut path: Vec<String> = Vec::new();
    let mut root: Option<String> = None;
    let mut uniqueid_type: Option<String> = None;
    let mut rating_name_default = false;
    let mut current_actor: Option<NfoActor> = None;
    let mut first_episode_done = false;
    let mut buf = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if root.is_none() {
                    root = Some(name.clone());
                    nfo.kind = match name.as_str() {
                        "movie" => NfoKind::Movie,
                        "tvshow" => NfoKind::Show,
                        "episodedetails" => NfoKind::Episode,
                        _ => NfoKind::Other,
                    };
                    continue;
                }
                if name == "episodedetails" {
                    // Multi-episode NFOs repeat the root; the first one wins.
                    if path.is_empty() && root.as_deref() == Some("episodedetails") {
                        first_episode_done = true;
                    }
                    continue;
                }
                match name.as_str() {
                    "uniqueid" => {
                        uniqueid_type = e
                            .attributes()
                            .flatten()
                            .find(|a| a.key.local_name().as_ref() == b"type")
                            .map(|a| String::from_utf8_lossy(&a.value).to_lowercase());
                    }
                    "rating" if path.last().map(String::as_str) == Some("ratings") => {
                        let attrs: Vec<_> = e.attributes().flatten().collect();
                        rating_name_default = attrs.iter().any(|a| {
                            a.key.local_name().as_ref() == b"default" && a.value.as_ref() == b"true"
                        }) || nfo.rating.is_none();
                    }
                    "actor" => current_actor = Some(NfoActor::default()),
                    _ => {}
                }
                path.push(name);
                buf.clear();
            }
            Ok(Event::Text(t)) => {
                if let Ok(v) = t.xml_content() {
                    buf.push_str(&v);
                }
            }
            Ok(Event::CData(t)) => buf.push_str(&String::from_utf8_lossy(&t)),
            Ok(Event::GeneralRef(r)) => {
                let name = String::from_utf8_lossy(&r).into_owned();
                let ch = match name.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    n => n
                        .strip_prefix("#x")
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()))
                        .and_then(char::from_u32),
                };
                buf.extend(ch);
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if path.last() == Some(&name) && !first_episode_done {
                    let value = std::mem::take(&mut buf);
                    apply_field(
                        &mut nfo,
                        &path.join("/"),
                        &value,
                        &uniqueid_type,
                        rating_name_default,
                        &mut current_actor,
                    );
                }
                buf.clear();
                if name == "actor"
                    && let Some(a) = current_actor.take().filter(|a| !a.name.is_empty())
                {
                    nfo.actors.push(a);
                }
                if path.last() == Some(&name) {
                    path.pop();
                }
            }
            Ok(Event::Eof) => break,
            // A broken tag: keep what was read so far.
            Err(_) => break,
            _ => {}
        }
    }
    // Some tools append a provider URL after the XML.
    if let Some(end) = text.rfind('>') {
        ids_from_text(&text[end + 1..], &mut nfo);
    }
    nfo
}

fn apply_field(
    nfo: &mut Nfo,
    joined: &str,
    value: &str,
    uniqueid_type: &Option<String>,
    rating_name_default: bool,
    current_actor: &mut Option<NfoActor>,
) {
    let value = value.to_string();
    {
        {
            match joined {
                "title" => nfo.title = clean(&value),
                "originaltitle" => nfo.original_title = clean(&value),
                "year" => nfo.year = value.trim().parse().ok().filter(|y| *y > 1800),
                "plot" => nfo.plot = clean(&value),
                "outline" if nfo.plot.is_none() => nfo.plot = clean(&value),
                "tagline" => nfo.tagline = clean(&value),
                // `<set>` with child elements has only whitespace of its own.
                "set" | "set/name" => {
                    if let Some(v) = clean(&value) {
                        nfo.set = Some(v);
                    }
                }
                "rating" => nfo.rating = nfo.rating.or(value.trim().parse().ok()),
                "ratings/rating/value" if rating_name_default => {
                    nfo.rating = value.trim().parse().ok().or(nfo.rating)
                }
                "mpaa" | "certification" => nfo.content_rating = clean(&value),
                "premiered" | "aired" | "releasedate" => {
                    nfo.premiered = clean(&value);
                    if nfo.year.is_none() {
                        nfo.year = value.get(..4).and_then(|y| y.parse().ok());
                    }
                }
                "genre" => nfo.genres.extend(
                    value
                        .split(" / ")
                        .filter_map(clean)
                        .filter(|g| !nfo.genres.contains(g))
                        .collect::<Vec<_>>(),
                ),
                "uniqueid" => {
                    let p = match uniqueid_type.as_deref() {
                        Some("themoviedb") => "tmdb",
                        Some(other) => other,
                        None => "unknown",
                    };
                    let p = p.to_string();
                    nfo.add_id(&p, &value);
                }
                "tmdbid" => nfo.add_id("tmdb", &value),
                "imdbid" | "imdb_id" => nfo.add_id("imdb", &value),
                "tvdbid" => nfo.add_id("tvdb", &value),
                "id" => {
                    let v = value.trim();
                    if v.starts_with("tt") {
                        nfo.add_id("imdb", v);
                    } else if nfo.kind == NfoKind::Show {
                        // Kodi's <id> in tvshow.nfo is the TVDB id.
                        nfo.add_id("tvdb", v);
                    } else if nfo.kind == NfoKind::Movie && v.chars().all(|c| c.is_ascii_digit()) {
                        nfo.add_id("tmdb", v);
                    }
                }
                "director" => nfo.directors.extend(clean(&value)),
                "credits" | "writer" => nfo.writers.extend(clean(&value)),
                "actor/name" => {
                    if let Some(a) = current_actor.as_mut() {
                        a.name = value.trim().to_string();
                    }
                }
                "actor/role" => {
                    if let Some(a) = current_actor.as_mut() {
                        a.role = clean(&value);
                    }
                }
                "season" => nfo.season = value.trim().parse().ok(),
                "episode" => nfo.episode = value.trim().parse().ok(),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_kodi_movie_nfo() {
        let nfo = parse(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>
<movie>
    <title>The Matrix</title>
    <originaltitle>The Matrix</originaltitle>
    <ratings>
        <rating name="imdb" max="10"><value>8.7</value><votes>1</votes></rating>
        <rating name="themoviedb" max="10" default="true"><value>8.2</value></rating>
    </ratings>
    <plot>Set in the 22nd century &amp; beyond.</plot>
    <tagline>Free your mind</tagline>
    <mpaa>Rated R</mpaa>
    <uniqueid type="imdb">tt0133093</uniqueid>
    <uniqueid type="tmdb" default="true">603</uniqueid>
    <genre>Action</genre>
    <genre>Science Fiction</genre>
    <premiered>1999-03-30</premiered>
    <director>Lana Wachowski</director>
    <credits>Lilly Wachowski</credits>
    <actor><name>Keanu Reeves</name><role>Neo</role><order>0</order></actor>
    <actor><name>Carrie-Anne Moss</name><role>Trinity</role></actor>
</movie>"#,
        );
        assert_eq!(nfo.kind, NfoKind::Movie);
        assert_eq!(nfo.title.as_deref(), Some("The Matrix"));
        assert_eq!(nfo.year, Some(1999), "year from <premiered>");
        assert_eq!(nfo.rating, Some(8.2), "the default rating wins");
        assert_eq!(
            nfo.plot.as_deref(),
            Some("Set in the 22nd century & beyond.")
        );
        assert_eq!(nfo.id("tmdb"), Some("603"));
        assert_eq!(nfo.id("imdb"), Some("tt0133093"));
        assert_eq!(nfo.genres, ["Action", "Science Fiction"]);
        assert_eq!(nfo.directors, ["Lana Wachowski"]);
        assert_eq!(nfo.writers, ["Lilly Wachowski"]);
        assert_eq!(nfo.actors.len(), 2);
        assert_eq!(nfo.actors[0].role.as_deref(), Some("Neo"));
        assert_eq!(nfo.content_rating.as_deref(), Some("Rated R"));
    }

    #[test]
    fn reads_show_and_episode_nfos() {
        let show = parse(
            "<tvshow><title>Northern Lights</title><year>2006</year><id>79669</id><genre>Comedy / Drama</genre></tvshow>",
        );
        assert_eq!(show.kind, NfoKind::Show);
        assert_eq!(show.id("tvdb"), Some("79669"), "<id> in tvshow.nfo is TVDB");
        assert_eq!(show.genres, ["Comedy", "Drama"]);
        let ep = parse(
            "<episodedetails><title>The Holiday</title><season>1</season><episode>1</episode><aired>2006-02-20</aired></episodedetails>\
             <episodedetails><title>Second half</title><season>1</season><episode>2</episode></episodedetails>",
        );
        assert_eq!(ep.kind, NfoKind::Episode);
        assert_eq!(
            (ep.title.as_deref(), ep.season, ep.episode),
            (Some("The Holiday"), Some(1), Some(1)),
            "the first episode of a multi-episode NFO"
        );
        assert_eq!(ep.year, Some(2006));
    }

    #[test]
    fn url_only_and_broken_nfos() {
        let url = parse("https://www.themoviedb.org/movie/603-the-matrix\n");
        assert_eq!(url.id("tmdb"), Some("603"));
        assert_eq!(url.kind, NfoKind::Other);
        let imdb = parse("http://www.imdb.com/title/tt0133093/");
        assert_eq!(imdb.id("imdb"), Some("tt0133093"));
        let tail = parse("<movie><title>X</title></movie>\nhttps://www.themoviedb.org/movie/42");
        assert_eq!(
            (tail.title.as_deref(), tail.id("tmdb")),
            (Some("X"), Some("42"))
        );
        let broken = parse("<movie><title>Half</title><plot>never closed");
        assert_eq!(broken.title.as_deref(), Some("Half"));
        assert!(parse("just some release notes").is_empty());
    }
}
