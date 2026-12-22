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

/// The longest name hunch reads, in bytes: `PATH_MAX`, the longest a local path can be.
///
/// A path built in memory (an import, a test) can be longer, and hunch takes seconds on
/// a name of hundreds of kilobytes (TD-23). The rest of such a name is ignored, so
/// identification stays bounded whatever path it is given.
const MAX_NAME: usize = 4096;

fn capped(name: &str) -> &str {
    if name.len() <= MAX_NAME {
        return name;
    }
    let mut end = MAX_NAME;
    while end > 0 && !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

/// A release year: the four digits of a film, between 1888 and 2100.
fn year_value(s: &str) -> Option<i32> {
    let trimmed = s.trim();
    trimmed
        .parse::<i32>()
        .ok()
        .filter(|y| (1888..=2100).contains(y))
        .filter(|_| trimmed.len() == 4)
}

fn is_year(s: &str) -> bool {
    year_value(s).is_some()
}

/// Every release year in `name`, in order.
///
/// A year is four digits on their own, so `1080p`, `x265` and `S01E01` are not years.
/// The last one is the film's year, because a release name puts it after the title:
/// `2001 A Space Odyssey (1968)` is the 1968 film, not the 2001 one.
fn years(name: &str) -> Vec<i32> {
    let bytes = name.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        // Both ends of the run are char boundaries: a run starts right after a byte that
        // is not a digit, which is the last byte of whatever character came before it.
        let inside_word = (start > 0 && bytes[start - 1].is_ascii_alphanumeric())
            || (i < bytes.len() && bytes[i].is_ascii_alphanumeric());
        if !inside_word {
            found.extend(year_value(&name[start..i]));
        }
    }
    found
}

/// The last `(year)` in a name: `Film (2019)/Film.mkv` → 2019.
fn parenthesised_year(name: &str) -> Option<i32> {
    let mut year = None;
    let mut from = 0;
    while let Some(open) = name[from..].find('(').map(|i| from + i) {
        let content = open + 1;
        let Some(close) = name[content..].find(')').map(|i| content + i) else {
            break;
        };
        if let Some(found) = year_value(&name[content..close]) {
            year = Some(found);
        }
        from = close + 1;
    }
    year
}

/// `Show (2019)` → `Show`.
fn without_year(folder: &str) -> String {
    let trimmed = folder.trim();
    for (open, close) in [('(', ')'), ('[', ']')] {
        if trimmed.ends_with(close)
            && let Some(start) = trimmed.rfind(open)
            && is_year(&trimmed[start + 1..trimmed.len() - 1])
        {
            return tidy(&trimmed[..start]);
        }
    }
    tidy(trimmed)
}

/// hunch reads a number at the end of a title as a season and an episode (`Blade Runner
/// 2049` becomes `Blade Runner`, season 20, episode 49). When the file name continues
/// the title with exactly those digits, they belong to the title.
fn title_with_number(title: &str, stem: &str, guess: &hunch::HunchResult) -> Option<String> {
    let (season, episode) = (guess.season()?, guess.episode()?);
    let digits = format!("{season}{episode}");
    let rest = stem.strip_prefix(title)?.strip_prefix(' ')?;
    let number = rest.split(' ').next()?;
    (number == digits).then(|| format!("{title} {digits}"))
}

/// hunch leaves `Part Two` out of a title, as it does for a film split into several
/// files. When the part follows the title directly, as a word and a number of their own,
/// it names another film: `Dune Part Two (2024)`, `The Godfather Part II`. A part after
/// the year, or written as one word, is a piece of a file: `Gladiator (2000) part1`.
fn title_with_part(title: &str, stem: &str, dirs: &[String]) -> Option<String> {
    let folder = dirs.last().map(String::as_str).unwrap_or("");
    if let Some(whole) = part_after(title, stem) {
        // `Gladiator (2000)/Gladiator Part 1`: the folder names the film.
        let named_by_folder = without_year(folder) != tidy(folder)
            && same_words(&without_year(folder), title)
            && years(stem).is_empty();
        return (!named_by_folder).then_some(whole);
    }
    part_after(title, &tidy(folder))
}

/// The letters and digits of each word, in lower case; a dash on its own is no word.
fn plain_words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split_whitespace().map(plain).filter(|w| !w.is_empty())
}

fn plain(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn same_words(a: &str, b: &str) -> bool {
    plain_words(a).eq(plain_words(b))
}

/// `title` with the part that follows it in `name`, written as it is there.
fn part_after(title: &str, name: &str) -> Option<String> {
    let mut words = name
        .split_whitespace()
        .map(|w| (w, plain(w)))
        .filter(|(_, p)| !p.is_empty());
    for wanted in plain_words(title) {
        if words.next()?.1 != wanted {
            return None;
        }
    }
    let (part, plain_part) = words.next()?;
    let (number, plain_number) = words.next()?;
    if plain_part != "part" || !is_part_number(&plain_number) {
        return None;
    }
    // Without the dash or colon before it: providers write that in every way.
    let trim = |w: &'_ str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let (part, number) = (trim(part), trim(number));
    Some(format!("{title} {part} {number}"))
}

const ROMAN_PARTS: [&str; 12] = [
    "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii",
];
const PART_WORDS: [&str; 10] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];

/// One or two digits, a Roman numeral or a number in words.
fn is_part_number(word: &str) -> bool {
    (word.len() <= 2 && !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()))
        || ROMAN_PARTS.contains(&word)
        || PART_WORDS.contains(&word)
}

fn movie(relative: &Path) -> Identification {
    let path = path_str(relative);
    let name = capped(&path);
    let guess = hunch::hunch(name);
    let dirs = folders(relative);
    let stem = tidy(&file_stem(relative));
    let extension = relative
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase());
    let mut title = guess.title().map(str::to_string);
    // hunch reads a name that is only a year as the year plus the extension as the
    // title (`2012.mkv` → year 2012, title `mkv`).
    if title.as_deref().map(str::to_lowercase) == extension {
        title = None;
    }
    // hunch reads a name without an extension as its folder (`folder/clip` → `folder`).
    if relative.extension().is_none() && title.as_deref() == dirs.first().map(String::as_str) {
        title = None;
    }
    let title = match title {
        Some(t) if !t.trim().is_empty() => t,
        _ => stem.clone(),
    };
    let title = if title.is_empty() {
        stem.clone()
    } else {
        title
    };
    let title = title_with_number(&title, &stem, &guess)
        .or_else(|| title_with_part(&title, &stem, &dirs))
        .unwrap_or(title);
    // A title that is itself a year (`1917`, `2012`) is the film's title, not its year:
    // the year is the one in the folder, or, failing that, the one a release name puts
    // after the title.
    let year = if is_year(&title) {
        parenthesised_year(name).or_else(|| guess.year().filter(|y| y.to_string() != title))
    } else {
        parenthesised_year(name).or_else(|| guess.year())
    };
    Identification::Movie { title, year }
}

/// hunch leaves the country out of a show's name, and what follows a dash:
/// `The Office (US)` becomes `The Office`, `Star Trek - Voyager` becomes
/// `Star Trek`. Both are other shows, so they are put back.
fn whole_show_name(show: String, dirs: &[String], stem: &str) -> String {
    let after = |name: &str| -> Option<String> {
        let head = name.get(..show.len())?;
        let rest = &name[show.len()..];
        (head.eq_ignore_ascii_case(&show) && rest.starts_with(' ')).then(|| rest.trim().to_string())
    };
    let folders: Vec<String> = dirs.iter().map(|d| without_year(d)).collect();
    // The dash is part of the name only when the show has a folder with the
    // same name; otherwise `Show - Title - 05` would be ambiguous.
    for folder in &folders {
        let Some(rest) = after(folder).filter(|r| r.starts_with("- ")) else {
            continue;
        };
        let first = rest[2..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_lowercase();
        let season = matches!(
            first.trim_end_matches(|c: char| c.is_ascii_digit()),
            "s" | "season" | "series" | "säsong" | "staffel" | "saison" | "specials" | "complete"
        );
        let same = stem
            .get(..folder.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(folder));
        if !season && same {
            return folder.clone();
        }
    }
    // One way of writing it, so `US` and `(US)` are the same show.
    folders
        .iter()
        .map(String::as_str)
        .chain([stem])
        .filter_map(after)
        .find_map(|rest| kinora_core::country::country(rest.split_whitespace().next()?))
        .filter(|_| show.chars().any(char::is_lowercase))
        .map_or(show.clone(), |(name, _)| format!("{show} ({name})"))
}

fn episode(relative: &Path) -> Option<Identification> {
    let guess = hunch::hunch(capped(&path_str(relative)));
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
    let dirs = folders(relative);
    let show = guess
        .title()
        .map(str::to_string)
        .or_else(|| dirs.first().map(|f| without_year(f)))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tidy(&file_stem(relative)));
    let show = whole_show_name(show, &dirs, &tidy(&file_stem(relative)));
    // The show's year is the one in its folder: `1923 (2022)/1923.S01E01E02.mkv` is the
    // 2022 show, while the 1923 in the file name is not a year at all.
    let year = dirs
        .iter()
        .filter_map(|d| years(d).last().copied())
        .next_back()
        .or_else(|| guess.year());
    Some(Identification::Episode {
        show,
        year,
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
    fn a_part_in_the_title_is_another_film_and_a_piece_of_a_file_is_not() {
        for (path, title, year) in [
            ("Dune.Part.Two.2024.2160p.mkv", "Dune Part Two", Some(2024)),
            ("Dune - Part Two (2024).mkv", "Dune Part Two", Some(2024)),
            ("Dune: Part Two (2024).mkv", "Dune Part Two", Some(2024)),
            ("dune part two (2024).mkv", "dune part two", Some(2024)),
            (
                "Dune Part Two (2024)/movie.mkv",
                "Dune Part Two",
                Some(2024),
            ),
            (
                "Dune Part Two (2024)/dune.2024.mkv",
                "Dune Part Two",
                Some(2024),
            ),
            (
                "The.Godfather.Part.II.1974.mkv",
                "The Godfather Part II",
                Some(1974),
            ),
            // Without a year only the part tells it from the first film.
            ("The Godfather Part II.mkv", "The Godfather Part II", None),
            ("The Hangover Part III.mkv", "The Hangover Part III", None),
            (
                "The Godfather/The Godfather Part II (1974).mkv",
                "The Godfather Part II",
                Some(1974),
            ),
            (
                "Harry Potter and the Deathly Hallows - Part 1 (2010).mkv",
                "Harry Potter and the Deathly Hallows Part 1",
                Some(2010),
            ),
            // Pieces of one film.
            ("Gladiator (2000) part1.avi", "Gladiator", Some(2000)),
            ("Gladiator.2000.part2.avi", "Gladiator", Some(2000)),
            ("Gladiator (2000) Part 2.avi", "Gladiator", Some(2000)),
            ("Gladiator part1.avi", "Gladiator", None),
            ("Gladiator-pt2.avi", "Gladiator", None),
            (
                "Gladiator (2000)/Gladiator Part 1.avi",
                "Gladiator",
                Some(2000),
            ),
            // "Part" as an ordinary word.
            (
                "The Parts You Lose (2019).mkv",
                "The Parts You Lose",
                Some(2019),
            ),
            ("Part of Me (2012).mkv", "Part of Me", Some(2012)),
        ] {
            assert_eq!(
                id(LibraryKind::Movies, path),
                Identification::Movie {
                    title: title.into(),
                    year
                },
                "{path}"
            );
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

    /// Names people really have: a year in the title, a title that is only a year, a
    /// name without an extension.
    #[test]
    fn hard_movie_names() {
        let cases: &[(&str, &str, Option<i32>)] = &[
            (
                "2001 A Space Odyssey (1968)/2001 A Space Odyssey (1968).mkv",
                "2001 A Space Odyssey",
                Some(1968),
            ),
            (
                "2001 A Space Odyssey (1968).mkv",
                "2001 A Space Odyssey",
                Some(1968),
            ),
            (
                "Arrival.2016.2160p.UHD.BluRay.x265-GROUP.mkv",
                "Arrival",
                Some(2016),
            ),
            ("1917.2019.1080p.BluRay.x264-GROUP.mkv", "1917", Some(2019)),
            ("1917/1917.mkv", "1917", None),
            (
                "12 Angry Men (1957)/12 Angry Men (1957).mkv",
                "12 Angry Men",
                Some(1957),
            ),
            ("Se7en (1995)/Se7en.1995.1080p.mkv", "Se7en", Some(1995)),
            (
                "Blade Runner 2049 (2017)/Blade Runner 2049.mkv",
                "Blade Runner 2049",
                Some(2017),
            ),
            (
                "Blade Runner 2049.2017.1080p.BluRay.mkv",
                "Blade Runner 2049",
                Some(2017),
            ),
            (
                "Fahrenheit 451 (2018)/Fahrenheit 451.mkv",
                "Fahrenheit 451",
                Some(2018),
            ),
            ("1984/1984.mkv", "1984", None),
            ("2012.mkv", "2012", None),
            ("2012 (2009)/2012.mkv", "2012", Some(2009)),
            ("Amélie (2001)/Amélie (2001).mkv", "Amélie", Some(2001)),
            (
                "Der.Untergang.2004.German.1080p.mkv",
                "Der Untergang",
                Some(2004),
            ),
            (
                "Some Folder/A Film Without Extension",
                "A Film Without Extension",
                None,
            ),
            ("folder/no_ext_file", "no ext file", None),
        ];
        for (path, title, year) in cases {
            assert_eq!(
                id(LibraryKind::Movies, path),
                Identification::Movie {
                    title: (*title).into(),
                    year: *year
                },
                "{path}"
            );
        }
    }

    /// Episodes with more than one number, a season folder, absolute numbering and a
    /// show whose title or year the file name gets wrong.
    #[test]
    fn hard_episode_names() {
        struct Row {
            path: &'static str,
            show: &'static str,
            year: Option<i32>,
            season: i32,
            episode: i32,
            episode_end: Option<i32>,
            title: Option<&'static str>,
        }
        let cases = [
            Row {
                path: "Show/Show.S01E01E02.mkv",
                show: "Show",
                year: None,
                season: 1,
                episode: 1,
                episode_end: Some(2),
                title: None,
            },
            Row {
                path: "Show/Show.S01E01-E02.mkv",
                show: "Show",
                year: None,
                season: 1,
                episode: 1,
                episode_end: Some(2),
                title: None,
            },
            Row {
                path: "Doctor Who/1x03 - The Unquiet Dead.avi",
                show: "Doctor Who",
                year: None,
                season: 1,
                episode: 3,
                episode_end: None,
                title: Some("The Unquiet Dead"),
            },
            Row {
                path: "Show/Season 02/[Group] Show - 05 [1080p].mkv",
                show: "Show",
                year: None,
                season: 2,
                episode: 5,
                episode_end: None,
                title: None,
            },
            Row {
                path: "The 100 (2014)/Season 01/The.100.S01E01.mkv",
                show: "The 100",
                year: Some(2014),
                season: 1,
                episode: 1,
                episode_end: None,
                title: None,
            },
            Row {
                path: "1923 (2022)/1923.S01E01E02.mkv",
                show: "1923",
                year: Some(2022),
                season: 1,
                episode: 1,
                episode_end: Some(2),
                title: None,
            },
            Row {
                path: "Anime/[Group] Anime - 105 [1080p].mkv",
                show: "Anime",
                year: None,
                season: 1,
                episode: 105,
                episode_end: None,
                title: None,
            },
            Row {
                path: "Show (2019)/Season 01/Show.S01E05.mkv",
                show: "Show",
                year: Some(2019),
                season: 1,
                episode: 5,
                episode_end: None,
                title: None,
            },
            Row {
                path: "The Office (US)/Season 02/The Office (US) - S02E03 - The Dundies.mkv",
                show: "The Office (US)",
                year: None,
                season: 2,
                episode: 3,
                episode_end: None,
                title: Some("The Dundies"),
            },
            Row {
                path: "The Office (UK) (2001)/Season 01/The Office - S01E02.mkv",
                show: "The Office (UK)",
                year: Some(2001),
                season: 1,
                episode: 2,
                episode_end: None,
                title: None,
            },
            Row {
                path: "TV/Ghosts.US.S01E01.1080p.WEB.mkv",
                show: "Ghosts (US)",
                year: None,
                season: 1,
                episode: 1,
                episode_end: None,
                title: None,
            },
            Row {
                path: "The Bridge (SE)/Season 01/The Bridge (SE) - S01E01.mkv",
                show: "The Bridge (SE)",
                year: None,
                season: 1,
                episode: 1,
                episode_end: None,
                title: None,
            },
            Row {
                path: "This Is Us/Season 01/This.Is.Us.S01E01.mkv",
                show: "This Is Us",
                year: None,
                season: 1,
                episode: 1,
                episode_end: None,
                title: None,
            },
            Row {
                path: "Star Trek - Voyager/Season 01/Star Trek - Voyager - S01E01.mkv",
                show: "Star Trek - Voyager",
                year: None,
                season: 1,
                episode: 1,
                episode_end: None,
                title: None,
            },
            Row {
                path: "Show/Show - Season 1/Show - Season 1 - S01E04.mkv",
                show: "Show",
                year: None,
                season: 1,
                episode: 4,
                episode_end: None,
                title: None,
            },
            Row {
                path: "Some Show/Season 3/Some.Show.S03E07.720p.mkv",
                show: "Some Show",
                year: None,
                season: 3,
                episode: 7,
                episode_end: None,
                title: None,
            },
        ];
        for row in cases {
            assert_eq!(
                id(LibraryKind::Tv, row.path),
                Identification::Episode {
                    show: row.show.into(),
                    year: row.year,
                    season: row.season,
                    episode: row.episode,
                    episode_end: row.episode_end,
                    title: row.title.map(str::to_string)
                },
                "{}",
                row.path
            );
        }
    }

    #[test]
    fn a_very_long_name_is_capped() {
        // hunch takes seconds on a name of this length; the cap keeps identification of
        // a name that is not a path fast, whatever its length (TD-23).
        let timed = |name: String| {
            let started = std::time::Instant::now();
            let identified = id(LibraryKind::Movies, &name);
            assert!(matches!(identified, Identification::Movie { .. }));
            started.elapsed()
        };
        // Compared with a name at the cap, so that a busy machine is as slow at both.
        let at_the_cap = timed("Some.Title.2019.".repeat(MAX_NAME / 16));
        let took = timed(format!("{}.mkv", "Some.Title.2019.".repeat(100_000)));
        assert!(
            took < at_the_cap * 5 + std::time::Duration::from_secs(1),
            "a 1.6 MB name took {took:?}, one of 4 KB {at_the_cap:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_read_lossily() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = Path::new(OsStr::from_bytes(b"Films/Film \xff 2001.mkv"));
        match identify(LibraryKind::Movies, path, None) {
            Identification::Movie { .. } => {}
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
