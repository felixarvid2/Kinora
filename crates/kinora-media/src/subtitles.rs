//! External subtitle files that sit next to a video.
//!
//! File names are untrusted input: a folder can hold any number of sidecars
//! and each one is read once for every video in it, so both the work done
//! for one video and the list it gets are capped (see TD-22).

use std::path::{Path, PathBuf};

use kinora_core::MediaKind;
use serde::Serialize;

/// Sidecars looked at for one video. A film has a few dozen at most, so a
/// folder with more than this holds another show's subtitles and only the
/// first ones are read, however large the folder is.
const MAX_SIDECARS: usize = 1_000;

/// Sidecars listed for one video, the first in path order. The variants of
/// one film (a handful of languages, forced and SDH copies) are far fewer;
/// more is a folder shared by several videos.
const MAX_SUBTITLES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitle {
    pub path: PathBuf,
    /// File extension, lowercase (`srt`, `ass`, ...).
    pub format: String,
    pub language: Option<String>,
    pub forced: bool,
}

/// Find subtitles for `video` among `siblings`, the files beside it (on a
/// share, their local mirror): `Film.srt`, `Film.en.srt`,
/// `Film.sv.forced.ass`, `Film.en.sdh.srt`, ...
///
/// The stem is compared without case, and the rest of the name is read for
/// a language (two or three letters, `en` or `swe`), a `forced` flag (or
/// `foreign`) and an `sdh` (or `cc`, `hi`) marker, in any order. At most
/// [`MAX_SIDECARS`] siblings are read and at most [`MAX_SUBTITLES`] listed.
pub fn find_for(video: &Path, siblings: &[PathBuf]) -> Vec<ExternalSubtitle> {
    let Some(stem) = video
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
    else {
        return vec![];
    };
    let mut out: Vec<ExternalSubtitle> = siblings
        .iter()
        .take(MAX_SIDECARS)
        .filter(|p| MediaKind::from_path(p) == Some(MediaKind::Subtitle))
        .filter_map(|p| {
            let name = p.file_stem()?.to_string_lossy().to_lowercase();
            let rest = if name == stem {
                ""
            } else {
                name.strip_prefix(&stem)?.strip_prefix('.')?
            };
            let mut language = None;
            let mut forced = false;
            for part in rest.split('.').filter(|s| !s.is_empty()) {
                match part {
                    "forced" | "foreign" => forced = true,
                    "sdh" | "cc" | "hi" | "default" => {}
                    p if (2..=3).contains(&p.len())
                        && p.chars().all(|c| c.is_ascii_alphabetic()) =>
                    {
                        language.get_or_insert_with(|| p.to_string());
                    }
                    _ => {}
                }
            }
            Some(ExternalSubtitle {
                path: p.clone(),
                format: p.extension()?.to_string_lossy().to_lowercase(),
                language,
                forced,
            })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.truncate(MAX_SUBTITLES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        PathBuf::from("/m")
    }

    /// The found sidecars as (file name, language, forced, format).
    fn names(video: &str, sidecars: &[&str]) -> Vec<(String, Option<String>, bool, String)> {
        let siblings: Vec<PathBuf> = sidecars.iter().map(|n| folder().join(n)).collect();
        find_for(&folder().join(video), &siblings)
            .into_iter()
            .map(|s| {
                (
                    s.path.file_name().unwrap().to_string_lossy().into_owned(),
                    s.language,
                    s.forced,
                    s.format,
                )
            })
            .collect()
    }

    #[test]
    fn hard_sidecar_names() {
        // (video, sidecar, language, forced, format)
        let rows: &[(&str, &str, Option<&str>, bool, &str)] = &[
            ("Film.mkv", "Film.srt", None, false, "srt"),
            ("Film.mkv", "film.sv.srt", Some("sv"), false, "srt"),
            ("Film.mkv", "Film.swe.srt", Some("swe"), false, "srt"),
            ("Film.mkv", "film.en.forced.srt", Some("en"), true, "srt"),
            ("Film.mkv", "film.en.sdh.srt", Some("en"), false, "srt"),
            ("Film.mkv", "film.eng.SDH.srt", Some("eng"), false, "srt"),
            ("Film.mkv", "film.sv.sdh.cc.srt", Some("sv"), false, "srt"),
            ("Film.mkv", "film.forced.srt", None, true, "srt"),
            ("Film.mkv", "film.foreign.srt", None, true, "srt"),
            ("Film.mkv", "film.sdh.srt", None, false, "srt"),
            ("Film.mkv", "film.hi.srt", None, false, "srt"),
            ("Film.mkv", "film.forced.sv.ass", Some("sv"), true, "ass"),
            ("Film.mkv", "film.SV.FORCED.SSA", Some("sv"), true, "ssa"),
            ("Film.mkv", "FILM.EN.SRT", Some("en"), false, "srt"),
            ("Film.mkv", "Film.VTT", None, false, "vtt"),
            ("Film.mkv", "Film.ttml", None, false, "ttml"),
            ("Film.mkv", "Film.2020.srt", None, false, "srt"),
            ("Film.mkv", "Film.1080p.srt", None, false, "srt"),
            (
                "Film (2019).mkv",
                "Film (2019).sv.srt",
                Some("sv"),
                false,
                "srt",
            ),
            (
                "Film (2019).mkv",
                "film (2019).en.forced.SRT",
                Some("en"),
                true,
                "srt",
            ),
        ];
        for &(video, sidecar, language, forced, format) in rows {
            let got = names(video, &[sidecar]);
            assert_eq!(
                got,
                vec![(
                    sidecar.to_string(),
                    language.map(String::from),
                    forced,
                    format.to_string()
                )],
                "{video} with {sidecar}"
            );
        }
    }

    #[test]
    fn only_sidecars_of_that_video_are_found() {
        let got = names(
            "Film (2021).mkv",
            &[
                "Film (2020).srt",
                "Film (2021) extras.srt",
                "Film.srt",
                "Other Film.sv.srt",
                "Film (2021).sv.srt.bak",
                "Film (2021).nfo",
                "Film (2021)",
            ],
        );
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn at_most_max_sidecars_are_read() {
        let mut siblings: Vec<PathBuf> = (0..MAX_SIDECARS)
            .map(|i| folder().join(format!("Other {i}.en.srt")))
            .collect();
        // A matching sidecar after the cap is not read.
        siblings.push(folder().join("Film.sv.srt"));
        assert!(find_for(&folder().join("Film.mkv"), &siblings).is_empty());
    }

    #[test]
    fn at_most_max_subtitles_are_listed() {
        // Every one of these matches, with a language tag.
        let siblings: Vec<PathBuf> = (0..2 * MAX_SUBTITLES)
            .map(|i| folder().join(format!("Film.{i:02}.en.srt")))
            .collect();
        let got = find_for(&folder().join("Film.mkv"), &siblings);
        let mut want: Vec<String> = siblings.iter().map(|p| p.display().to_string()).collect();
        want.sort();
        want.truncate(MAX_SUBTITLES);
        let listed: Vec<String> = got.iter().map(|s| s.path.display().to_string()).collect();
        assert_eq!(listed, want);
        assert!(got.iter().all(|s| s.language.as_deref() == Some("en")));
    }

    #[test]
    fn a_name_that_is_not_utf8_is_read_lossily() {
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;

            let name = OsString::from_vec(b"Film.\xff\xfe.srt".to_vec());
            let siblings = vec![folder().join(&name)];
            let got = find_for(&folder().join("Film.mkv"), &siblings);
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].language, None);
            assert_eq!(got[0].format, "srt");
        }
    }

    #[test]
    fn a_path_without_a_name_finds_nothing() {
        let siblings = vec![folder().join("Film.srt")];
        assert!(find_for(Path::new("/"), &siblings).is_empty());
        assert!(find_for(Path::new(""), &siblings).is_empty());
    }

    #[test]
    fn matches_by_name_language_and_forced_flag() {
        let video = PathBuf::from("/m/Film (2020).mkv");
        let siblings: Vec<PathBuf> = [
            "Film (2020).srt",
            "Film (2020).en.srt",
            "Film (2020).sv.forced.ass",
            "Film (2020).Swe.SDH.srt",
            "Other Film.srt",
            "Film (2020).nfo",
            "Film (2020) extras.srt",
        ]
        .iter()
        .map(|n| PathBuf::from("/m").join(n))
        .collect();
        let found = find_for(&video, &siblings);
        let summary: Vec<(String, Option<&str>, bool)> = found
            .iter()
            .map(|s| {
                (
                    s.path.file_name().unwrap().to_string_lossy().into_owned(),
                    s.language.as_deref(),
                    s.forced,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("Film (2020).Swe.SDH.srt".into(), Some("swe"), false),
                ("Film (2020).en.srt".into(), Some("en"), false),
                ("Film (2020).srt".into(), None, false),
                ("Film (2020).sv.forced.ass".into(), Some("sv"), true),
            ]
        );
    }
}
