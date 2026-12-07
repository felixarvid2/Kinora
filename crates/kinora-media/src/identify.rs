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

/// The longest name hunch is given. A path on a local file system is at most
/// `PATH_MAX` (4 096 bytes on Linux), so the cut only affects a path that is
/// not a file name at all, and it keeps identification linear in what it reads.
const MAX_NAME_CHARS: usize = 4096;

fn path_str(relative: &Path) -> String {
    let path = relative.to_string_lossy().replace('\\', "/");
    match path.char_indices().nth(MAX_NAME_CHARS) {
        Some((cut, _)) => path[..cut].to_string(),
        None => path,
    }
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

/// A folder name without a trailing `(2019)` year: `1923 (2022)` → `1923`.
fn tidy_folder(name: &str) -> String {
    let name = tidy(name);
    let trimmed = name.trim();
    if let Some((head, tail)) = trimmed.rsplit_once(" (")
        && let Some(year) = tail.strip_suffix(')')
        && year.len() == 4
        && year.chars().all(|c| c.is_ascii_digit())
    {
        return tidy(head);
    }
    trimmed.to_string()
}

/// A name that is a title and nothing else (`2012.mkv`, `2012`) is read by
/// hunch as a year and an extension, so its "title" is the extension and
/// the file name is the best guess left.
fn is_extension(title: &str, relative: &Path) -> bool {
    let extension = relative
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    !extension.is_empty() && title.eq_ignore_ascii_case(extension)
}

fn title_of(guess: &hunch::HunchResult, relative: &Path) -> String {
    match guess.title() {
        Some(title) if !title.is_empty() && !is_extension(title, relative) => title.to_string(),
        _ => tidy(&file_stem(relative)),
    }
}

/// The release year from the name. hunch lists every four-digit year in the
/// name in the order they appear, and the last one is the release year:
/// `2001 A Space Odyssey (1968)` names both 2001 (part of the title) and
/// 1968 (the film's year). A number that starts the title is part of the
/// title, so `2012` alone does not make a year.
fn release_year(guess: &hunch::HunchResult, title: &str) -> Option<i32> {
    let leading = title.split_whitespace().next().unwrap_or_default();
    guess
        .all(hunch::Property::Year)
        .iter()
        .filter_map(|year| year.parse::<i32>().ok())
        .rev()
        .find(|year| leading != year.to_string().as_str())
}

fn movie(relative: &Path) -> Identification {
    let guess = hunch::hunch(&path_str(relative));
    let title = title_of(&guess, relative);
    Identification::Movie {
        year: release_year(&guess, &title),
        title,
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
    let show = match guess.title() {
        Some(title) if !title.is_empty() && !is_extension(title, relative) => title.to_string(),
        _ => folders(relative)
            .first()
            .map(|folder| tidy_folder(folder))
            .filter(|folder| !folder.is_empty())
            .unwrap_or_else(|| tidy(&file_stem(relative))),
    };
    Some(Identification::Episode {
        year: release_year(&guess, &show),
        show,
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

    #[test]
    fn hard_movie_names() {
        // Names people really use: a year that is part of the title, release
        // tags, Unicode, a name that is only a number, and no extension.
        let cases: &[(&str, &str, Option<i32>)] = &[
            (
                "2001 A Space Odyssey (1968)/2001 A Space Odyssey (1968).mkv",
                "2001 A Space Odyssey",
                Some(1968),
            ),
            ("1917.2019.1080p.BluRay.x264-GROUP.mkv", "1917", Some(2019)),
            ("12.Angry.Men.1957.1080p.mkv", "12 Angry Men", Some(1957)),
            ("2012 (2009)/2012.mkv", "2012", Some(2009)),
            ("2012.mkv", "2012", None),
            ("2012", "2012", None),
            ("2012 (2009)/2012", "2012", Some(2009)),
            (
                "Arrival.2016.2160p.UHD.BluRay.x265-GROUP.mkv",
                "Arrival",
                Some(2016),
            ),
            ("Amélie (2001)/Amélie.2001.1080p.mkv", "Amélie", Some(2001)),
            ("Se7en (1995)/Se7en.1995.1080p.mkv", "Se7en", Some(1995)),
            (
                "The Grand Budapest Hotel (2014)/The Grand Budapest Hotel (2014).mp4",
                "The Grand Budapest Hotel",
                Some(2014),
            ),
            (
                "No Extension Movie (1994)",
                "No Extension Movie",
                Some(1994),
            ),
            ("Some Movie 1999", "Some Movie", Some(1999)),
        ];
        for (name, title, year) in cases {
            assert_eq!(
                id(LibraryKind::Movies, name),
                Identification::Movie {
                    title: (*title).into(),
                    year: *year
                },
                "{name}"
            );
        }
    }

    #[test]
    fn hard_episode_names() {
        // (name, show, year, season, episode, episode_end, episode title)
        type Case = (
            &'static str,
            &'static str,
            Option<i32>,
            i32,
            i32,
            Option<i32>,
            Option<&'static str>,
        );
        let cases: &[Case] = &[
            ("Show/Show.S01E01E02.mkv", "Show", None, 1, 1, Some(2), None),
            (
                "Show/Show.S01E01-E02.mkv",
                "Show",
                None,
                1,
                1,
                Some(2),
                None,
            ),
            (
                "Doctor Who/1x03 - The Unquiet Dead.avi",
                "Doctor Who",
                None,
                1,
                3,
                None,
                Some("The Unquiet Dead"),
            ),
            (
                "Show/Season 02/Breaking.Bad.S02E05.720p.mkv",
                "Breaking Bad",
                None,
                2,
                5,
                None,
                None,
            ),
            // Absolute numbering, common for anime, belongs to season 1.
            (
                "[Group] One Piece/One Piece - 1015.mkv",
                "One Piece",
                None,
                1,
                1015,
                None,
                None,
            ),
            (
                "[SubsPlease] Show - 012 (1080p) [ABCD1234].mkv",
                "Show",
                None,
                1,
                12,
                None,
                None,
            ),
            // A number that is the show's name is not the show's year.
            (
                "The 100 (2014)/The.100.S01E01.mkv",
                "The 100",
                Some(2014),
                1,
                1,
                None,
                None,
            ),
            (
                "1923 (2022)/1923.S01E01E02.mkv",
                "1923",
                Some(2022),
                1,
                1,
                Some(2),
                None,
            ),
            (
                "Amélie (2001)/Amélie.S01E01.mkv",
                "Amélie",
                Some(2001),
                1,
                1,
                None,
                None,
            ),
        ];
        for (name, show, year, season, episode, episode_end, title) in cases {
            assert_eq!(
                id(LibraryKind::Tv, name),
                Identification::Episode {
                    show: (*show).into(),
                    year: *year,
                    season: *season,
                    episode: *episode,
                    episode_end: *episode_end,
                    title: title.map(String::from),
                },
                "{name}"
            );
        }
    }

    #[test]
    fn a_name_that_is_not_utf8_is_read_lossily() {
        #[cfg(unix)]
        {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;

            let path = Path::new(OsStr::from_bytes(b"film\xff (2019).mkv"));
            assert_eq!(
                identify(LibraryKind::Movies, path, None),
                Identification::Movie {
                    title: "film\u{fffd}".into(),
                    year: Some(2019)
                }
            );
        }
    }

    #[test]
    fn a_very_long_name_is_identified_in_bounded_time() {
        use std::sync::mpsc;
        use std::time::Duration;

        // 100 000 characters in 20 000 words, as a release name would be
        // written. hunch reads at most `MAX_NAME_CHARS` of it, so this has to
        // finish quickly; without the cut hunch alone takes seconds on a name
        // this long and the test fails.
        let name = "word.".repeat(20_000);
        assert_eq!(name.len(), 100_000);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let movies = identify(LibraryKind::Movies, Path::new(&name), None);
            let tv = identify(LibraryKind::Tv, Path::new(&name), None);
            let _ = tx.send((movies, tv));
        });
        let (movies, tv) = match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(got) => got,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("a 100 000-character name took more than 5 s to identify")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("identifying a 100 000-character name panicked")
            }
        };
        assert!(matches!(movies, Identification::Movie { .. }));
        assert!(matches!(tv, Identification::Video { .. }));
    }
}
