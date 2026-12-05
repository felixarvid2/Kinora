//! Decide what a file is from its path (and, for music, its tags).
//!
//! Video names are parsed with `hunch`, a port of guessit. The result is a
//! best guess; the library keeps it as "unmatched" until a metadata provider
//! confirms it, and users can always correct it.

use std::path::{Component, Path};

use kinora_core::LibraryKind;
use serde::Serialize;

use crate::MediaProbe;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Identification {
    Movie {
        title: String,
        year: Option<i32>,
    },
    Episode {
        show: String,
        year: Option<i32>,
        season: i32,
        episode: i32,
        /// Last episode of a multi-episode file (`S01E01-E02`).
        episode_end: Option<i32>,
        title: Option<String>,
    },
    Track {
        artist: String,
        album: String,
        title: String,
        track: Option<i32>,
        disc: Option<i32>,
        year: Option<i32>,
        genre: Option<String>,
    },
    /// A video that is not a movie or an episode (home videos, clips).
    Video {
        title: String,
        year: Option<i32>,
    },
}

/// Identify a file. `relative` is its path relative to the library folder.
pub fn identify(kind: LibraryKind, relative: &Path, probe: Option<&MediaProbe>) -> Identification {
    match kind {
        LibraryKind::Movies => movie(relative),
        LibraryKind::Tv | LibraryKind::Anime => {
            episode(relative).unwrap_or_else(|| video(relative, probe))
        }
        LibraryKind::Music => track(relative, probe),
        LibraryKind::HomeVideos | LibraryKind::Other => video(relative, probe),
    }
}

fn path_str(relative: &Path) -> String {
    relative.to_string_lossy().replace('\\', "/")
}

fn file_stem(relative: &Path) -> String {
    relative
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Directory names from the library root down, without the file name.
fn folders(relative: &Path) -> Vec<String> {
    let parent = relative.parent().unwrap_or(Path::new(""));
    parent
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// `The.Big.Film` → `The Big Film`.
fn tidy(s: &str) -> String {
    let spaced: String = s
        .chars()
        .map(|c| if c == '.' || c == '_' { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn movie(relative: &Path) -> Identification {
    let guess = hunch::hunch(&path_str(relative));
    let title = guess
        .title()
        .map(str::to_string)
        .unwrap_or_else(|| tidy(&file_stem(relative)));
    Identification::Movie {
        title,
        year: guess.year(),
    }
}

fn episode(relative: &Path) -> Option<Identification> {
    let guess = hunch::hunch(&path_str(relative));
    let episode = guess.episode()?;
    let episodes: Vec<i32> = guess
        .all(hunch::Property::Episode)
        .iter()
        .filter_map(|e| e.parse().ok())
        .collect();
    let episode_end = episodes
        .iter()
        .copied()
        .max()
        .filter(|last| *last > episode);
    // Without a season marker (common for anime) the episode belongs to season 1.
    let season = guess.season().unwrap_or(1);
    let show = guess
        .title()
        .map(str::to_string)
        .or_else(|| folders(relative).first().map(|f| tidy(f)))
        .unwrap_or_else(|| tidy(&file_stem(relative)));
    Some(Identification::Episode {
        show,
        year: guess.year(),
        season,
        episode,
        episode_end,
        title: guess.episode_title().map(str::to_string),
    })
}

/// Leading number of `3/12` or `03`.
fn number(s: &str) -> Option<i32> {
    s.split('/').next()?.trim().parse().ok()
}

fn year_of(s: &str) -> Option<i32> {
    s.get(..4)?
        .parse()
        .ok()
        .filter(|y| (1800..=2200).contains(y))
}

fn track(relative: &Path, probe: Option<&MediaProbe>) -> Identification {
    let tag = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| probe.and_then(|p| p.tag(k)))
            .map(str::to_string)
    };
    let dirs = folders(relative);
    let stem = file_stem(relative);
    // Fallback layout: Artist/Album/NN - Title.ext
    let (path_track, path_title) = match stem.split_once(" - ").or_else(|| stem.split_once(". ")) {
        Some((n, t)) if n.trim().chars().all(|c| c.is_ascii_digit()) && !n.trim().is_empty() => {
            (n.trim().parse().ok(), t.trim().to_string())
        }
        _ => (None, tidy(&stem)),
    };
    let album_dir = dirs.last().cloned();
    let artist_dir = if dirs.len() >= 2 {
        dirs.get(dirs.len() - 2).cloned()
    } else {
        None
    };
    Identification::Track {
        artist: tag(&["album_artist", "album artist", "artist"])
            .or(artist_dir)
            .unwrap_or_else(|| "Unknown Artist".into()),
        album: tag(&["album"])
            .or(album_dir)
            .unwrap_or_else(|| "Unknown Album".into()),
        title: tag(&["title"]).unwrap_or(path_title),
        track: tag(&["track"]).as_deref().and_then(number).or(path_track),
        disc: tag(&["disc", "discnumber"]).as_deref().and_then(number),
        year: tag(&["date", "year", "originaldate"])
            .as_deref()
            .and_then(year_of),
        genre: tag(&["genre"]),
    }
}

fn video(relative: &Path, probe: Option<&MediaProbe>) -> Identification {
    let title = probe
        .and_then(|p| p.tag("title"))
        .map(str::to_string)
        .unwrap_or_else(|| tidy(&file_stem(relative)));
    let year = probe
        .and_then(|p| p.tag("creation_time").or(p.tag("date")))
        .and_then(year_of);
    Identification::Video { title, year }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn id(kind: LibraryKind, p: &str) -> Identification {
        identify(kind, Path::new(p), None)
    }

    #[test]
    fn movies_from_release_names_and_folders() {
        assert_eq!(
            id(
                LibraryKind::Movies,
                "Arrival.2016.2160p.UHD.BluRay.x265-GROUP.mkv"
            ),
            Identification::Movie {
                title: "Arrival".into(),
                year: Some(2016)
            }
        );
        assert_eq!(
            id(
                LibraryKind::Movies,
                "The Grand Budapest Hotel (2014)/The Grand Budapest Hotel (2014).mp4"
            ),
            Identification::Movie {
                title: "The Grand Budapest Hotel".into(),
                year: Some(2014)
            }
        );
        match id(LibraryKind::Movies, "home/clip_without_year.avi") {
            Identification::Movie { year: None, .. } => {}
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn episodes_with_seasons_and_multi_episode_files() {
        match id(
            LibraryKind::Tv,
            "Breaking Bad/Season 02/Breaking.Bad.S02E05.720p.mkv",
        ) {
            Identification::Episode {
                show,
                season,
                episode,
                episode_end,
                ..
            } => {
                assert_eq!(
                    (show.as_str(), season, episode, episode_end),
                    ("Breaking Bad", 2, 5, None)
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        match id(LibraryKind::Tv, "Show/Show.S01E01E02.mkv") {
            Identification::Episode {
                episode,
                episode_end,
                ..
            } => assert_eq!((episode, episode_end), (1, Some(2))),
            other => panic!("unexpected {other:?}"),
        }
        match id(LibraryKind::Tv, "Doctor Who/1x03 - The Unquiet Dead.avi") {
            Identification::Episode {
                season, episode, ..
            } => assert_eq!((season, episode), (1, 3)),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tv_files_without_episode_numbers_become_videos() {
        assert!(matches!(
            id(LibraryKind::Tv, "Show/Behind the scenes.mkv"),
            Identification::Video { .. }
        ));
    }

    #[test]
    fn music_prefers_tags_then_path() {
        let probe = MediaProbe {
            container: Some("flac".into()),
            duration_ms: Some(1000),
            bitrate: None,
            streams: vec![],
            tags: HashMap::from([
                ("artist".into(), "Robyn".into()),
                ("album".into(), "Body Talk".into()),
                ("title".into(), "Dancing On My Own".into()),
                ("track".into(), "3/15".into()),
                ("date".into(), "2010-11-22".into()),
            ]),
            chapters: 0,
        };
        assert_eq!(
            identify(LibraryKind::Music, Path::new("x/y/z.flac"), Some(&probe)),
            Identification::Track {
                artist: "Robyn".into(),
                album: "Body Talk".into(),
                title: "Dancing On My Own".into(),
                track: Some(3),
                disc: None,
                year: Some(2010),
                genre: None,
            }
        );
        match id(LibraryKind::Music, "ABBA/Arrival/02 - Dancing Queen.mp3") {
            Identification::Track {
                artist,
                album,
                title,
                track,
                ..
            } => {
                assert_eq!(
                    (artist.as_str(), album.as_str(), title.as_str(), track),
                    ("ABBA", "Arrival", "Dancing Queen", Some(2))
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        match id(LibraryKind::Music, "loose.ogg") {
            Identification::Track { artist, album, .. } => assert_eq!(
                (artist.as_str(), album.as_str()),
                ("Unknown Artist", "Unknown Album")
            ),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn home_videos_use_tidy_names() {
        assert_eq!(
            id(LibraryKind::HomeVideos, "2019/summer_at.the_lake.mp4"),
            Identification::Video {
                title: "summer at the lake".into(),
                year: None
            }
        );
    }
}
