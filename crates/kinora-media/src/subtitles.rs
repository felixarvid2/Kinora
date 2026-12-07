//! External subtitle files that sit next to a video.

use std::path::{Path, PathBuf};

use kinora_core::MediaKind;
use serde::Serialize;

/// The most subtitle files looked at for one video. Every video in a folder is
/// offered every file in it, and a folder of sidecars is untrusted input: one
/// video has a few dozen variants at most, so a folder with thousands does not
/// make every scan of it slow.
pub const MAX_SIDECARS: usize = 1000;
/// The most subtitles listed for one video, the first [`MAX_SUBTITLES`] in path
/// order. More than a few dozen languages, forced and SDH copies of one video
/// is not a real library, and every one of them is a row in the database.
pub const MAX_SUBTITLES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitle {
    pub path: PathBuf,
    /// File extension, lowercase (`srt`, `ass`, ...).
    pub format: String,
    pub language: Option<String>,
    pub forced: bool,
}

/// Find subtitles for `video` among `siblings` (files in the same folder):
/// `Film.srt`, `Film.en.srt`, `Film.sv.forced.ass`, ...
///
/// At most [`MAX_SIDECARS`] subtitle files are looked at, and at most
/// [`MAX_SUBTITLES`] subtitles are listed, the first in path order. Hostile
/// names are skipped, never panicked on.
pub fn find_for(video: &Path, siblings: &[PathBuf]) -> Vec<ExternalSubtitle> {
    let Some(stem) = video
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
    else {
        return vec![];
    };
    let mut out: Vec<ExternalSubtitle> = siblings
        .iter()
        .filter(|p| MediaKind::from_path(p) == Some(MediaKind::Subtitle))
        .take(MAX_SIDECARS)
        .filter_map(|p| sidecar(&stem, p))
        .collect();
    // Sort before cutting, so which subtitles are kept does not depend on the
    // order the folder listing happens to come back in, as long as the folder
    // holds no more than MAX_SIDECARS subtitle files (beyond that, which ones
    // are looked at follows the listing order).
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.truncate(MAX_SUBTITLES);
    out
}

/// `path` as a subtitle of a video named `stem` (without case), if its name
/// belongs to that video.
fn sidecar(stem: &str, path: &Path) -> Option<ExternalSubtitle> {
    let name = path.file_stem()?.to_string_lossy().to_lowercase();
    let rest = if name == stem {
        ""
    } else {
        name.strip_prefix(stem)?.strip_prefix('.')?
    };
    let mut language = None;
    let mut forced = false;
    for part in rest.split('.').filter(|s| !s.is_empty()) {
        match part {
            "forced" | "foreign" => forced = true,
            "sdh" | "cc" | "hi" | "default" => {}
            // A two- or three-letter part is the language (`sv`, `swe`); the
            // first one wins, so `Film.en.sv.srt` is English.
            part if (2..=3).contains(&part.len())
                && part.chars().all(|c| c.is_ascii_alphabetic()) =>
            {
                language.get_or_insert_with(|| part.to_string());
            }
            _ => {}
        }
    }
    Some(ExternalSubtitle {
        path: path.to_path_buf(),
        format: path.extension()?.to_string_lossy().to_lowercase(),
        language,
        forced,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(video: &str, sidecars: &[&str]) -> Vec<(String, Option<String>, bool)> {
        let video = PathBuf::from(video);
        let siblings: Vec<PathBuf> = sidecars.iter().map(PathBuf::from).collect();
        find_for(&video, &siblings)
            .iter()
            .map(|s| {
                (
                    s.path.file_name().unwrap().to_string_lossy().into_owned(),
                    s.language.clone(),
                    s.forced,
                )
            })
            .collect()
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

    #[test]
    fn hard_sidecar_names() {
        // (video, sidecar, language, forced, format)
        let rows: &[(&str, &str, Option<&str>, bool, &str)] = &[
            ("film.mkv", "film.sv.srt", Some("sv"), false, "srt"),
            ("film.mkv", "Film.swe.srt", Some("swe"), false, "srt"),
            ("film.mkv", "film.en.forced.srt", Some("en"), true, "srt"),
            ("film.mkv", "film.en.sdh.srt", Some("en"), false, "srt"),
            ("film.mkv", "film.eng.SDH.srt", Some("eng"), false, "srt"),
            ("film.mkv", "film.sv.sdh.cc.srt", Some("sv"), false, "srt"),
            ("film.mkv", "film.forced.sv.ass", Some("sv"), true, "ass"),
            ("film.mkv", "film.sv.foreign.ssa", Some("sv"), true, "ssa"),
            (
                "film.mkv",
                "film.en.hi.default.srt",
                Some("en"),
                false,
                "srt",
            ),
            // The first language wins.
            ("film.mkv", "film.en.sv.srt", Some("en"), false, "srt"),
            // Case does not matter for the name or the extension.
            ("FILM.mkv", "film.EN.SRT", Some("en"), false, "srt"),
            ("Film.MKV", "Film.En.sRt", Some("en"), false, "srt"),
            ("film.mkv", "film.SV.srt", Some("sv"), false, "srt"),
            // A part that is not a language tag is ignored.
            ("film.mkv", "Film.VTT", None, false, "vtt"),
            ("film.mkv", "Film.ttml", None, false, "ttml"),
            ("film.mkv", "Film.2020.srt", None, false, "srt"),
            ("film.mkv", "Film.1080p.srt", None, false, "srt"),
            ("film.mkv", "Film.e.srt", None, false, "srt"),
            ("film.mkv", "Film.iso639.srt", None, false, "srt"),
            // A year in a title is part of the title.
            (
                "Blade Runner 2049 (2017).mkv",
                "Blade Runner 2049 (2017).en.forced.srt",
                Some("en"),
                true,
                "srt",
            ),
            (
                "Blade Runner 2049 (2017).mkv",
                "Blade Runner 2049 (2017).sv.srt",
                Some("sv"),
                false,
                "srt",
            ),
            // Dots in the title do not confuse the name.
            (
                "Mr. Robot.S01E01.mkv",
                "Mr. Robot.S01E01.en.srt",
                Some("en"),
                false,
                "srt",
            ),
        ];
        for &(video, sidecar, language, forced, format) in rows {
            let found = find_for(&PathBuf::from(video), &[PathBuf::from(sidecar)]);
            assert_eq!(found.len(), 1, "{sidecar}");
            assert_eq!(found[0].language.as_deref(), language, "{sidecar}");
            assert_eq!(found[0].forced, forced, "{sidecar}");
            assert_eq!(found[0].format, format, "{sidecar}");
        }
    }

    #[test]
    fn only_sidecars_of_that_video_are_found() {
        let found = found(
            "Movies/Film (2020).mkv",
            &[
                "Movies/Film (2021).srt",
                "Movies/Other Film.srt",
                "Movies/Films (2020).srt",
                "Movies/Film (2020).nfo",
                "Movies/Film (2020)",
                "Movies/Film (2020).en.srt",
            ],
        );
        assert_eq!(
            found,
            vec![("Film (2020).en.srt".into(), Some("en".into()), false)]
        );
    }

    #[test]
    fn at_most_max_sidecars_are_read() {
        let video = PathBuf::from("Film.mkv");
        let other = |i: usize| PathBuf::from(format!("Other {i}.srt"));
        let mut siblings: Vec<PathBuf> = (0..MAX_SIDECARS).map(other).collect();
        siblings.push(PathBuf::from("Film.en.srt"));
        // The matching sidecar comes after the last file read.
        assert!(find_for(&video, &siblings).is_empty());

        // The last file read is still looked at.
        siblings[MAX_SIDECARS - 1] = PathBuf::from("Film.en.srt");
        siblings.pop();
        let found = find_for(&video, &siblings);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, PathBuf::from("Film.en.srt"));
    }

    #[test]
    fn at_most_max_subtitles_are_listed() {
        let video = PathBuf::from("Film.mkv");
        // Given in reverse, so sorting by path before cutting is what is tested.
        let siblings: Vec<PathBuf> = (0..64)
            .rev()
            .map(|i| PathBuf::from(format!("Film.{i:02}.srt")))
            .collect();
        let found = find_for(&video, &siblings);
        let names: Vec<String> = found
            .iter()
            .map(|s| s.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        let expected: Vec<String> = (0..MAX_SUBTITLES)
            .map(|i| format!("Film.{i:02}.srt"))
            .collect();
        assert_eq!(names, expected);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_read_lossily() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let video = PathBuf::from(OsString::from_vec(b"/m/Film.mkv".to_vec()));
        let sidecar = PathBuf::from(OsString::from_vec(b"/m/Film.\xff.en.srt".to_vec()));
        let found = find_for(&video, &[sidecar]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].language.as_deref(), Some("en"));
        assert_eq!(found[0].format, "srt");

        // The video's own name may be the invalid one too.
        let video = PathBuf::from(OsString::from_vec(b"/m/Film.\xff.mkv".to_vec()));
        let sidecar = PathBuf::from(OsString::from_vec(b"/m/Film.\xff.sv.srt".to_vec()));
        let found = find_for(&video, &[sidecar]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].language.as_deref(), Some("sv"));
    }

    #[test]
    fn a_path_without_a_name_finds_nothing() {
        assert!(find_for(Path::new("/"), &[PathBuf::from("/m/Film.en.srt")]).is_empty());
        assert!(find_for(Path::new("Film.mkv"), &[PathBuf::from("..")]).is_empty());
        assert!(find_for(Path::new("Film.mkv"), &[]).is_empty());
    }
}
