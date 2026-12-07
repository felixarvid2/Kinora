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

/// hunch is not linear in the name it is given. A real relative path cannot
/// be longer than `PATH_MAX` (4 096 bytes on Linux), and no file system allows
/// a single name longer than about 1 KiB (`NAME_MAX` is 255 bytes on Linux and
/// 255 UTF-16 units on Windows and macOS), so each part is cut. A name that is
/// not a real path (an in-memory test path, for example) cannot make
/// identification slow.
const MAX_PATH_CHARS: usize = 4096;
const MAX_COMPONENT_CHARS: usize = 1024;

fn hunch_name(relative: &Path) -> String {
    let name = path_str(relative);
    let name = cut_chars(&name, MAX_PATH_CHARS);
    name.split('/')
        .map(|part| cut_chars(part, MAX_COMPONENT_CHARS))
        .collect::<Vec<_>>()
        .join("/")
}

fn cut_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((cut, _)) => &s[..cut],
        None => s,
    }
}

fn file_stem(relative: &Path) -> String {
    relative
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A four-digit year-like number in one path component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct YearToken {
    value: i32,
    /// Byte offsets in the component.
    start: usize,
    end: usize,
    /// Written as `(2019)` or `[2019]`, which marks it as a release year.
    bracketed: bool,
}

/// Year-like numbers in one folder or file name. A number is a year only when
/// it stands alone: `2160p`, `S2020E01`, `x264` and `1080p` are not years.
fn year_tokens(component: &str) -> Vec<YearToken> {
    let bytes = component.as_bytes();
    let mut tokens = Vec::new();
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
        let end = i;
        if end - start != 4 {
            continue;
        }
        let before_ok = component[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = component[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if !before_ok || !after_ok {
            continue;
        }
        let Ok(value) = component[start..end].parse::<i32>() else {
            continue;
        };
        if !(1800..=2200).contains(&value) {
            continue;
        }
        let before = component[..start]
            .chars()
            .rev()
            .find(|c| !c.is_whitespace());
        let after = component[end..].chars().find(|c| !c.is_whitespace());
        let bracketed = matches!(before, Some('(' | '[')) && matches!(after, Some(')' | ']'));
        tokens.push(YearToken {
            value,
            start,
            end,
            bracketed,
        });
    }
    tokens
}

fn path_components(relative: &Path) -> Vec<String> {
    relative
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// The release year of a name. A bracketed year wins, because that is how a
/// name marks a film's year (`Film (2019)`); otherwise the last unbracketed
/// year that is not part of a title is used.
fn release_year(relative: &Path) -> Option<i32> {
    let components = path_components(relative);
    let last = components.len().saturating_sub(1);
    let stem = components.get(last);
    // A top folder that is only a year is a release-year folder (`2019/Film.mkv`),
    // unless the file name starts with the same year (`1923/1923.S01E01.mkv`):
    // then the year is the title of a show or film.
    let repeated = stem.and_then(|stem| {
        year_tokens(stem)
            .into_iter()
            .find(|t| t.start == 0 && !t.bracketed)
            .map(|t| t.value)
    });
    let mut bracketed = None;
    let mut bare = None;
    for (index, component) in components.iter().enumerate() {
        for token in year_tokens(component) {
            if token.bracketed {
                bracketed = Some(token.value);
                continue;
            }
            if token.start == 0 {
                // A year at the start of the file name is part of its title
                // (`2001 A Space Odyssey`, `1917`, `2012`).
                if index == last {
                    continue;
                }
                // A year at the start of a folder is part of its title when
                // more words follow (`2001 A Space Odyssey`) or the file name
                // repeats it as its title (`1923/1923.S01E01.mkv`).
                let after = &component[token.end..];
                let has_words = after.chars().any(|c| c.is_alphanumeric());
                if has_words || repeated == Some(token.value) {
                    continue;
                }
            }
            bare = Some(token.value);
        }
    }
    bracketed.or(bare)
}

fn word_year(word: &str) -> Option<i32> {
    if word.len() != 4 || !word.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = word.parse().ok()?;
    (1800..=2200).contains(&value).then_some(value)
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// hunch sometimes reads a year that starts or ends a title as a release year
/// (`2001 A Space Odyssey`, `Blade Runner 2049`). Put such a year back next to
/// the title it belongs to. A year in brackets, or the release year, is not
/// part of the title.
fn with_title_years(title: &str, name: &str, release_year: Option<i32>) -> String {
    let path_words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let title_words = words(title);
    if title_words.is_empty() {
        return title.to_string();
    }
    let lowered: Vec<String> = path_words.iter().map(|w| w.to_lowercase()).collect();
    let Some(start) = lowered
        .windows(title_words.len())
        .position(|w| w == title_words.as_slice())
    else {
        return title.to_string();
    };
    let end = start + title_words.len();
    let mut begin = start;
    while begin > 0 {
        match word_year(path_words[begin - 1]) {
            Some(year) if Some(year) != release_year => begin -= 1,
            _ => break,
        }
    }
    let mut finish = end;
    while finish < path_words.len() {
        match word_year(path_words[finish]) {
            Some(year) if Some(year) != release_year => finish += 1,
            _ => break,
        }
    }
    if begin == start && finish == end {
        return title.to_string();
    }
    let mut out = String::new();
    if begin < start {
        out.push_str(&path_words[begin..start].join(" "));
        out.push(' ');
    }
    out.push_str(title);
    if finish > end {
        out.push(' ');
        out.push_str(&path_words[end..finish].join(" "));
    }
    out
}

fn strip_trailing_bracketed_year(s: &str) -> &str {
    let trimmed = s.trim_end();
    let close = match trimmed.chars().next_back() {
        Some(')') => '(',
        Some(']') => '[',
        _ => return s,
    };
    let Some(open) = trimmed.rfind(close) else {
        return s;
    };
    let inner = trimmed[open + 1..trimmed.len() - 1].trim();
    if word_year(inner).is_some() {
        trimmed[..open]
            .trim_end_matches([' ', '.', '_', '-'])
            .trim_end()
    } else {
        s
    }
}

fn strip_release_year(stem: &str, release_year: Option<i32>) -> &str {
    let stripped = strip_trailing_bracketed_year(stem);
    if stripped.len() != stem.len() {
        return stripped;
    }
    if let Some(year) = release_year {
        let trimmed = stem.trim_end();
        if let Some((head, tail)) = trimmed.rsplit_once([' ', '.', '_', '-'])
            && word_year(tail) == Some(year)
            && !head.trim().is_empty()
        {
            return head.trim_end_matches([' ', '.', '_', '-']);
        }
    }
    stem
}

/// A title taken from the file name, without its release year.
fn stem_title(relative: &Path, release_year: Option<i32>) -> String {
    let stem = file_stem(relative);
    let title = tidy(strip_release_year(&stem, release_year));
    if title.is_empty() { tidy(&stem) } else { title }
}

fn folder_title(relative: &Path) -> Option<String> {
    let folder = folders(relative).into_iter().next()?;
    let cleaned = tidy(strip_trailing_bracketed_year(&folder));
    (!cleaned.is_empty()).then_some(cleaned)
}

fn is_episode_marker(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    let bytes = word.as_bytes();
    (bytes.first() == Some(&b's') && bytes.get(1).is_some_and(u8::is_ascii_digit))
        || (bytes.first() == Some(&b'e') && bytes.get(1).is_some_and(u8::is_ascii_digit))
        || (bytes.first().is_some_and(u8::is_ascii_digit) && word.contains('x'))
}

/// A show title taken from the file name when hunch found none, cut before the
/// first season or episode marker.
fn show_from_stem(relative: &Path, release_year: Option<i32>) -> String {
    let stem = file_stem(relative);
    let parts: Vec<&str> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let cut = parts
        .iter()
        .position(|w| is_episode_marker(w))
        .unwrap_or(parts.len());
    let head = parts[..cut].join(" ");
    let head = if head.is_empty() { stem.clone() } else { head };
    let title = tidy(strip_release_year(&head, release_year));
    if title.is_empty() { tidy(&stem) } else { title }
}

fn is_container_title(title: &str, relative: &Path) -> bool {
    let Some(ext) = relative.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    if ext.is_empty() {
        return false;
    }
    let title = title.trim().to_ascii_lowercase();
    title == ext
        || (title.len() > ext.len() + 1
            && title.ends_with(&ext)
            && title.as_bytes()[title.len() - ext.len() - 1] == b' ')
}

fn title_for(
    relative: &Path,
    name: &str,
    guess_title: Option<&str>,
    release_year: Option<i32>,
    episode: bool,
) -> String {
    if let Some(title) = guess_title
        && !is_container_title(title, relative)
    {
        return with_title_years(title, name, release_year);
    }
    if episode {
        return folder_title(relative).unwrap_or_else(|| show_from_stem(relative, release_year));
    }
    let stem = file_stem(relative);
    let leading = year_tokens(&stem)
        .into_iter()
        .find(|t| t.start == 0 && !t.bracketed)
        .map(|t| &stem[t.start..t.end]);
    match (guess_title, leading) {
        // hunch read the extension as the title but the file name itself is
        // the title (`2012.mkv`, `2001.A.Space.Odyssey.mkv`).
        (Some(_), Some(_)) => stem_title(relative, release_year),
        // hunch read the extension as the title and the file name is no
        // title (`bd.mkv` in `Film (2019)/`); the folder has the title.
        (Some(_), None) => {
            folder_title(relative).unwrap_or_else(|| stem_title(relative, release_year))
        }
        // hunch found no title at all; the file name starts with a year that
        // is part of the title, and the rest are release tags (`2012.1080p`).
        (None, Some(year)) => year.to_string(),
        (None, None) => {
            folder_title(relative).unwrap_or_else(|| stem_title(relative, release_year))
        }
    }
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
    let name = hunch_name(relative);
    let guess = hunch::hunch(&name);
    let year = release_year(relative);
    Identification::Movie {
        title: title_for(relative, &name, guess.title(), year, false),
        year,
    }
}

fn episode(relative: &Path) -> Option<Identification> {
    let name = hunch_name(relative);
    let guess = hunch::hunch(&name);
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
    let year = release_year(relative);
    Some(Identification::Episode {
        show: title_for(relative, &name, guess.title(), year, true),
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

    fn movie_row(path: &str) -> (String, Option<i32>) {
        match id(LibraryKind::Movies, path) {
            Identification::Movie { title, year } => (title, year),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn hard_movie_names() {
        let rows = [
            (
                "2001 A Space Odyssey (1968).mkv",
                "2001 A Space Odyssey",
                Some(1968),
            ),
            (
                "2001.A.Space.Odyssey.1968.1080p.BluRay.x264-GROUP.mkv",
                "2001 A Space Odyssey",
                Some(1968),
            ),
            // A year at the start is part of the title, not the release year.
            ("2001 (1968)/2001.mkv", "2001", Some(1968)),
            (
                "2001.A.Space.Odyssey.1080p.BluRay.mkv",
                "2001 A Space Odyssey",
                None,
            ),
            ("1917 (2019)/1917.mkv", "1917", Some(2019)),
            ("1917.1080p.mkv", "1917", None),
            ("12 Angry Men (1957).mkv", "12 Angry Men", Some(1957)),
            ("Se7en.1995.1080p.mkv", "Se7en", Some(1995)),
            // A year inside a title is not a season and episode number.
            (
                "Blade Runner 2049 (2017)/Blade Runner 2049 (2017).mkv",
                "Blade Runner 2049",
                Some(2017),
            ),
            (
                "Blade Runner 2049 (2017).mkv",
                "Blade Runner 2049",
                Some(2017),
            ),
            (
                "Blade Runner 2049 (2017)/bd.mkv",
                "Blade Runner 2049",
                Some(2017),
            ),
            // A name that is only a title, with or without an extension.
            ("2012.mkv", "2012", None),
            ("2012 (2009)/2012.mkv", "2012", Some(2009)),
            ("2012/2012.mkv", "2012", None),
            ("2012.1080p.mkv", "2012", None),
            ("1984 (1984)/1984.mkv", "1984", Some(1984)),
            // A folder named after a release year, not a title.
            ("2019/Film.mkv", "Film", Some(2019)),
            ("Some Film (2019)", "Some Film", Some(2019)),
            ("no_extension_movie", "no extension movie", None),
            ("Amélie (2001).mkv", "Amélie", Some(2001)),
            ("Amelie.2001.mkv", "Amelie", Some(2001)),
        ];
        for (path, title, year) in rows {
            assert_eq!(movie_row(path), (title.to_string(), year), "{path}");
        }
    }

    type EpisodeRow = (String, Option<i32>, i32, i32, Option<i32>, Option<String>);

    fn episode_row(path: &str) -> EpisodeRow {
        match id(LibraryKind::Tv, path) {
            Identification::Episode {
                show,
                year,
                season,
                episode,
                episode_end,
                title,
            } => (show, year, season, episode, episode_end, title),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn hard_episode_names() {
        let rows: [(&str, EpisodeRow); 11] = [
            (
                "Show/Show.S01E01E02.mkv",
                ("Show".into(), None, 1, 1, Some(2), None),
            ),
            (
                "Show/Show.S01E01-E02.mkv",
                ("Show".into(), None, 1, 1, Some(2), None),
            ),
            (
                "Show/Show.S01E01E02E03.mkv",
                ("Show".into(), None, 1, 1, Some(3), None),
            ),
            (
                "Show/Show.1x02.mkv",
                ("Show".into(), None, 1, 2, None, None),
            ),
            (
                "Doctor Who/1x03 - The Unquiet Dead.avi",
                (
                    "Doctor Who".into(),
                    None,
                    1,
                    3,
                    None,
                    Some("The Unquiet Dead".into()),
                ),
            ),
            // Absolute anime numbering with a release-group tag.
            (
                "[SubsPlease] Show - 03 (1080p) [ABCD1234].mkv",
                ("Show".into(), None, 1, 3, None, None),
            ),
            (
                "The 100 (2014)/The.100.S01E01.mkv",
                ("The 100".into(), Some(2014), 1, 1, None, None),
            ),
            // The show is named after its year, not released that year.
            (
                "1923/1923.S01E01.mkv",
                ("1923".into(), None, 1, 1, None, None),
            ),
            // The show's year comes from its folder, not from its own title.
            (
                "1923 (2022)/1923.S01E01E02.mkv",
                ("1923".into(), Some(2022), 1, 1, Some(2), None),
            ),
            (
                "Amélie (2001)/Amélie.S01E01.mkv",
                ("Amélie".into(), Some(2001), 1, 1, None, None),
            ),
            (
                "Show/Season 2/Show.2x03.mkv",
                ("Show".into(), None, 2, 3, None, None),
            ),
        ];
        for (path, expected) in rows {
            assert_eq!(episode_row(path), expected, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_read_lossily() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let name = OsStr::from_bytes(b"Fil\xffm.2019.1080p.mkv");
        match identify(LibraryKind::Movies, Path::new(name), None) {
            Identification::Movie { title, year } => {
                assert!(title.contains("Fil"), "unexpected title {title:?}");
                assert_eq!(year, Some(2019));
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = identify(LibraryKind::Tv, Path::new(name), None);
    }

    #[test]
    fn a_very_long_name_is_identified_in_bounded_time() {
        // hunch's pipeline is superlinear in a name with many release tags;
        // this one takes minutes without the cap.
        let name = "Show.S01E01.1080p.WEB-DL.".repeat(5_000);
        assert!(name.len() > 100_000);
        let start = std::time::Instant::now();
        let (title, year) = movie_row(&name);
        assert!(!title.is_empty());
        assert_eq!(year, None);
        // About 0.3 s on a debug build; the bound leaves room for a slow, busy CI runner and still
        // fails without the cap, which takes minutes.
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "identification took {:?}",
            start.elapsed()
        );
    }
}
