//! NFO files next to the media (Kodi format): `movie.nfo` or `<file>.nfo`
//! for movies, `tvshow.nfo` for shows, `<file>.nfo` for episodes,
//! `album.nfo` and `artist.nfo` for music. Their fields count as the user's
//! own metadata; their provider ids let matching skip the search.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use kinora_db::{ArtworkSource, CreditInput, Database, DbResult, ItemMetadata, ProviderCollection};
use kinora_media::nfo::{self, Nfo, NfoKind};

use crate::artwork::{is_disc_dir, is_season_dir, name_of};

/// Provider ids worth keeping from an NFO.
const KNOWN_IDS: [&str; 5] = ["tmdb", "imdb", "tvdb", "tvmaze", "musicbrainz"];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FoundNfo {
    pub item_id: i64,
    pub path: PathBuf,
    /// The kind of item it is for, so a `tvshow.nfo` is not applied to an episode.
    pub expect: NfoKind,
}

fn existing(dir: &Path, names: &[String]) -> Option<PathBuf> {
    // Exact names first, then a case-insensitive match (NAS shares).
    for n in names {
        let p = dir.join(n);
        if p.is_file() {
            return Some(p);
        }
    }
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| lower.contains(&n.to_lowercase()))
        })
}

/// Which NFO belongs to which item. Never looks above a library folder.
pub fn find_nfos(sources: &[ArtworkSource], roots: &[PathBuf]) -> Vec<FoundNfo> {
    let is_root = |d: &Path| roots.iter().any(|r| r == d) || d.parent().is_none();
    let mut movies_per_dir: HashMap<PathBuf, usize> = HashMap::new();
    for s in sources
        .iter()
        .filter(|s| s.kind == "movie" || s.kind == "video")
    {
        if let Some(d) = Path::new(&s.path).parent() {
            *movies_per_dir.entry(d.to_path_buf()).or_default() += 1;
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push =
        |out: &mut Vec<FoundNfo>, item_id: i64, path: Option<PathBuf>, expect: NfoKind| {
            if let Some(path) = path
                && seen.insert(item_id)
            {
                out.push(FoundNfo {
                    item_id,
                    path,
                    expect,
                });
            }
        };
    for s in sources {
        let file = Path::new(&s.path);
        let (Some(dir), Some(stem)) = (file.parent(), file.file_stem().and_then(|s| s.to_str()))
        else {
            continue;
        };
        let own = format!("{stem}.nfo");
        match s.kind.as_str() {
            "movie" | "video" => {
                let mut names = vec![own];
                // Versions named "Movie (2019) - 720p.mkv" share "Movie (2019).nfo".
                if let Some((base, _)) = stem.rsplit_once(" - ") {
                    names.push(format!("{}.nfo", base.trim_end()));
                }
                if !is_root(dir) && movies_per_dir.get(dir) == Some(&1) {
                    names.push("movie.nfo".into());
                }
                push(&mut out, s.item_id, existing(dir, &names), NfoKind::Movie);
            }
            "episode" => {
                push(&mut out, s.item_id, existing(dir, &[own]), NfoKind::Episode);
                let show_dir = if is_season_dir(name_of(dir)) {
                    dir.parent().unwrap_or(dir)
                } else {
                    dir
                };
                if let Some((show_id, _)) = &s.grandparent
                    && !is_root(show_dir)
                {
                    push(
                        &mut out,
                        *show_id,
                        existing(show_dir, &["tvshow.nfo".into()]),
                        NfoKind::Show,
                    );
                }
            }
            "track" => {
                let album_dir = if is_disc_dir(name_of(dir)) {
                    dir.parent().unwrap_or(dir)
                } else {
                    dir
                };
                if is_root(album_dir) {
                    continue;
                }
                if let Some((album_id, _)) = &s.parent {
                    push(
                        &mut out,
                        *album_id,
                        existing(album_dir, &["album.nfo".into()]),
                        NfoKind::Other,
                    );
                }
                if let (Some((artist_id, _)), Some(artist_dir)) =
                    (&s.grandparent, album_dir.parent())
                    && !is_root(artist_dir)
                {
                    push(
                        &mut out,
                        *artist_id,
                        existing(artist_dir, &["artist.nfo".into()]),
                        NfoKind::Other,
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// Turn a parsed NFO into metadata for an item of the expected kind.
/// Returns None when the NFO is for a different kind of item.
pub fn to_metadata(n: &Nfo, expect: NfoKind) -> Option<ItemMetadata> {
    let fits = n.kind == expect
        || n.kind == NfoKind::Other
        // album.nfo / artist.nfo use their own root elements.
        || expect == NfoKind::Other;
    if !fits {
        return None;
    }
    let mut credits: Vec<CreditInput> = Vec::new();
    let person = |name: &str, role: &str, character: Option<String>| CreditInput {
        name: name.to_string(),
        role: role.to_string(),
        character,
        provider: None,
        external_id: None,
    };
    credits.extend(n.directors.iter().map(|d| person(d, "director", None)));
    credits.extend(n.writers.iter().map(|w| person(w, "writer", None)));
    credits.extend(
        n.actors
            .iter()
            .map(|a| person(&a.name, "actor", a.role.clone())),
    );
    Some(ItemMetadata {
        title: n.title.clone(),
        original_title: n.original_title.clone(),
        year: n.year,
        release_date: n.premiered.clone(),
        overview: n.plot.clone(),
        tagline: n.tagline.clone(),
        rating: n.rating,
        content_rating: n.content_rating.clone(),
        genres: (!n.genres.is_empty()).then(|| n.genres.clone()),
        credits,
        // Ids in an episode NFO identify the episode, not the show.
        external_ids: if expect == NfoKind::Episode {
            vec![]
        } else {
            n.ids
                .iter()
                .filter(|(p, _)| KNOWN_IDS.contains(&p.as_str()))
                .cloned()
                .collect()
        },
        // A movie set becomes a collection named like it.
        collection: n
            .set
            .as_ref()
            .filter(|_| expect == NfoKind::Movie)
            .map(|name| ProviderCollection {
                provider: "nfo".into(),
                external_id: name.to_lowercase(),
                name: name.clone(),
            }),
    })
}

/// Read an NFO, without ever loading more than [`nfo::MAX_BYTES`] of a file
/// (a scan must not read 50 MB because a file is named `.nfo`).
fn read_text(path: &Path) -> Option<String> {
    let len = std::fs::metadata(path).ok()?.len();
    // NFOs are small; a larger file is not one.
    if len >= nfo::MAX_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    let mut file = std::fs::File::open(path).ok()?;
    // The file may have grown since the metadata was read.
    std::io::Read::take(&mut file, nfo::MAX_BYTES as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn signature(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{mtime}-{}", meta.len()))
}

/// Find NFO files for a library and apply new or changed ones. Returns how
/// many were applied.
pub async fn apply_nfos(
    db: &Database,
    library_id: i64,
    roots: Vec<PathBuf>,
    mirrors: &crate::remote::Mirrors,
) -> DbResult<usize> {
    let mut sources = db.artwork_sources(library_id).await?;
    crate::remote::localise(&mut sources, mirrors);
    let found = tokio::task::spawn_blocking(move || {
        find_nfos(&sources, &roots)
            .into_iter()
            .filter_map(|f| {
                let sig = signature(&f.path)?;
                let text = read_text(&f.path)?;
                Some((f, sig, text))
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let mut applied = 0;
    for (f, sig, text) in found {
        let parsed = nfo::parse(&text);
        let Some(meta) = to_metadata(&parsed, f.expect) else {
            tracing::debug!(path = %f.path.display(), "NFO is for a different kind of item");
            continue;
        };
        if db.apply_local_metadata(f.item_id, &meta, &sig).await? {
            applied += 1;
        }
    }
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn src(
        item_id: i64,
        kind: &str,
        path: &Path,
        parent: Option<i64>,
        grand: Option<i64>,
    ) -> ArtworkSource {
        ArtworkSource {
            item_id,
            kind: kind.into(),
            path: path.to_string_lossy().into_owned(),
            parent: parent.map(|i| (i, "x".into())),
            parent_season: Some(1),
            grandparent: grand.map(|i| (i, "y".into())),
        }
    }

    #[test]
    fn finds_movie_show_and_episode_nfos() {
        let t = tempfile::tempdir().unwrap();
        let movies = t.path().join("Movies");
        let tv = t.path().join("TV");
        touch(&movies.join("Heat (1995)/Heat (1995).mkv"), "");
        touch(&movies.join("Heat (1995)/MOVIE.NFO"), "<movie/>");
        touch(&movies.join("Loose.mkv"), "");
        touch(&movies.join("movie.nfo"), "<movie/>"); // the root's: nobody's
        touch(&tv.join("Show/Season 1/Show.S01E01.mkv"), "");
        touch(
            &tv.join("Show/Season 1/Show.S01E01.nfo"),
            "<episodedetails/>",
        );
        touch(&tv.join("Show/tvshow.nfo"), "<tvshow/>");
        let sources = vec![
            src(
                1,
                "movie",
                &movies.join("Heat (1995)/Heat (1995).mkv"),
                None,
                None,
            ),
            src(2, "movie", &movies.join("Loose.mkv"), None, None),
            src(
                10,
                "episode",
                &tv.join("Show/Season 1/Show.S01E01.mkv"),
                Some(11),
                Some(12),
            ),
        ];
        let mut found: Vec<(i64, String, NfoKind)> =
            find_nfos(&sources, &[movies.clone(), tv.clone()])
                .into_iter()
                .map(|f| {
                    (
                        f.item_id,
                        // Lower case: on a case-insensitive disk (macOS)
                        // the same file is found by its expected spelling.
                        f.path.file_name().unwrap().to_string_lossy().to_lowercase(),
                        f.expect,
                    )
                })
                .collect();
        found.sort_by_key(|f| f.0);
        assert_eq!(
            found,
            vec![
                (1, "movie.nfo".into(), NfoKind::Movie),
                (10, "show.s01e01.nfo".into(), NfoKind::Episode),
                (12, "tvshow.nfo".into(), NfoKind::Show),
            ]
        );
    }

    #[test]
    fn reads_at_most_the_size_cap_from_a_file() {
        let t = tempfile::tempdir().unwrap();
        let small = t.path().join("small.nfo");
        std::fs::write(&small, "<movie><title>Small</title></movie>").unwrap();
        assert!(read_text(&small).is_some());

        // A file at the cap is not an NFO, so it is never read.
        let big = t.path().join("big.nfo");
        std::fs::write(&big, " ".repeat(nfo::MAX_BYTES)).unwrap();
        assert!(read_text(&big).is_none());

        // Invalid UTF-8 is replaced rather than refused.
        let latin = t.path().join("latin.nfo");
        std::fs::write(&latin, b"<movie><title>Caf\xe9</title></movie>").unwrap();
        let text = read_text(&latin).unwrap();
        assert_eq!(nfo::parse(&text).title.as_deref(), Some("Caf\u{fffd}"));
    }

    #[test]
    fn metadata_from_nfo_respects_the_item_kind() {
        let show = nfo::parse(
            "<tvshow><title>S</title><id>79669</id><actor><name>A</name><role>R</role></actor></tvshow>",
        );
        assert!(
            to_metadata(&show, NfoKind::Movie).is_none(),
            "a tvshow.nfo is not a movie's"
        );
        let m = to_metadata(&show, NfoKind::Show).unwrap();
        assert_eq!(m.external_ids, [("tvdb".to_string(), "79669".to_string())]);
        assert_eq!(m.credits[0].character.as_deref(), Some("R"));
        let ep = nfo::parse(
            "<episodedetails><title>E</title><uniqueid type=\"tvdb\">123</uniqueid></episodedetails>",
        );
        assert!(
            to_metadata(&ep, NfoKind::Episode)
                .unwrap()
                .external_ids
                .is_empty(),
            "episode ids are not show ids"
        );
        let url = nfo::parse("https://www.themoviedb.org/movie/603");
        let m = to_metadata(&url, NfoKind::Movie).unwrap();
        assert_eq!((m.title, m.external_ids.len()), (None, 1));
    }

    #[test]
    fn versions_share_an_nfo_and_movie_sets_become_collections() {
        let t = tempfile::tempdir().unwrap();
        let m = t.path().join("Movies");
        touch(&m.join("Alien (1979) - 720p.mkv"), "");
        touch(
            &m.join("Alien (1979).nfo"),
            "<movie><set><name>Alien Collection</name><overview/></set></movie>",
        );
        let sources = vec![src(
            1,
            "movie",
            &m.join("Alien (1979) - 720p.mkv"),
            None,
            None,
        )];
        let found = find_nfos(&sources, std::slice::from_ref(&m));
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("Alien (1979).nfo"));

        let parsed = nfo::parse(&std::fs::read_to_string(&found[0].path).unwrap());
        let meta = to_metadata(&parsed, NfoKind::Movie).unwrap();
        let c = meta.collection.unwrap();
        assert_eq!(
            (c.provider.as_str(), c.name.as_str()),
            ("nfo", "Alien Collection")
        );
        // The old flat form.
        let flat = nfo::parse("<movie><set>Heat Films</set></movie>");
        assert_eq!(flat.set.as_deref(), Some("Heat Films"));
    }
}
