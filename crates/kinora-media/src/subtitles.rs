//! External subtitle files that sit next to a video.

use std::path::{Path, PathBuf};

use kinora_core::MediaKind;
use serde::Serialize;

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
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
