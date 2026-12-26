//! mpv numbers tracks per file. A replacement encode may reorder them or
//! insert a commentary track at the old index.
use crate::{PlaybackSnapshot, Track, TrackKind};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Language {
    codes: Vec<String>,
}
static LANGUAGES: std::sync::LazyLock<Vec<Language>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("subtitle_languages.json"))
        .expect("valid subtitle language catalogue")
});

fn group(tag: &str) -> Option<&'static Language> {
    LANGUAGES
        .iter()
        .find(|l| l.codes.iter().any(|code| code.eq_ignore_ascii_case(tag)))
}

fn canonical(tag: &str) -> String {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    group(&tag).map(|l| l.codes[0].clone()).unwrap_or(tag)
}

/// Keep equivalent ISO 639 tags together before trying the next preference,
/// even on mpv versions matching literally. Shared with the settings picker.
pub(crate) fn subtitle_tags(preferences: &[String]) -> String {
    let mut tags = Vec::new();
    for pref in preferences {
        let tag = pref.trim().replace('_', "-");
        if let Some(language) = group(&tag) {
            if !tags.contains(&language.codes[0]) {
                tags.extend(language.codes.iter().cloned());
            }
        } else if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags.join(",")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleChoice {
    language: Option<String>,
    title: Option<String>,
    forced: bool,
    external: bool,
    file: Option<String>,
}

fn label(value: Option<&str>) -> Option<&str> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains("://"))
}

fn filename(track: &Track) -> Option<&str> {
    let path = track.external_filename.as_deref()?;
    if path.contains("://") {
        return None;
    }
    std::path::Path::new(path).file_name()?.to_str()
}

impl SubtitleChoice {
    pub fn current(snapshot: &PlaybackSnapshot) -> Option<Self> {
        let id = snapshot.subtitle_track?;
        let track = snapshot
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.id == id)?;
        Some(Self {
            language: label(track.language.as_deref()).map(canonical),
            title: label(track.title.as_deref()).map(str::to_owned),
            forced: track.forced,
            external: track.external,
            file: filename(track).map(str::to_owned),
        })
    }

    /// The file name is a match hint only. Never open a path supplied by a
    /// checkpoint. The caller has already added the known subtitle files.
    pub fn resolve(&self, tracks: &[Track], same_source_id: Option<i64>) -> Option<i64> {
        let subs = || tracks.iter().filter(|t| t.kind == TrackKind::Subtitle);
        if self.external
            && let Some(file) = &self.file
            && let Some(track) = subs().find(|t| t.external && filename(t) == Some(file))
        {
            return Some(track.id);
        }
        let mut best = None;
        for track in subs() {
            if track.forced != self.forced {
                continue;
            }
            let language = label(track.language.as_deref()).map(canonical);
            let name = label(track.title.as_deref());
            let title_matches = self
                .title
                .as_deref()
                .is_some_and(|s| name.is_some_and(|v| s.eq_ignore_ascii_case(v)));
            let id_matches = !self.external && !track.external && same_source_id == Some(track.id);
            if self.language.is_some() {
                if self.language != language {
                    continue;
                }
            } else if !title_matches && !id_matches {
                continue;
            }
            let rank = (
                title_matches,
                id_matches,
                self.external == track.external,
                name.is_none(),
            );
            if best.is_none_or(|(score, _)| rank > score) {
                best = Some((rank, track.id));
            }
        }
        best.map(|(_, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::parse_tracks;

    fn choice(tracks: &str) -> SubtitleChoice {
        SubtitleChoice::current(&PlaybackSnapshot {
            subtitle_track: Some(1),
            tracks: parse_tracks(tracks),
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn reordered_tracks_match_language_variant_and_forced_flag_before_number() {
        let saved = choice(r#"[{"type":"sub","id":1,"lang":"swe","title":"SDH"}]"#);
        let tracks = parse_tracks(
            r#"[
            {"type":"sub","id":1,"lang":"eng","title":"SDH"},
            {"type":"sub","id":2,"lang":"sv","title":"SDH","forced":true},
            {"type":"sub","id":3,"lang":"sv"},
            {"type":"sub","id":4,"lang":"SV","title":"sdh"}
        ]"#,
        );
        assert_eq!(saved.resolve(&tracks, None), Some(4));
        assert_eq!(saved.resolve(&tracks[..3], Some(1)), Some(3));
        assert_eq!(saved.resolve(&tracks[..2], Some(1)), None);
    }

    #[test]
    fn reopening_the_same_encode_preserves_the_second_identically_named_track() {
        let tracks = parse_tracks(
            r#"[
                {"type":"sub","id":1,"lang":"sv","title":"Swedish"},
                {"type":"sub","id":2,"lang":"sv","title":"Swedish"}
            ]"#,
        );
        let saved = SubtitleChoice::current(&PlaybackSnapshot {
            tracks: tracks.clone(),
            subtitle_track: Some(2),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(saved.resolve(&tracks, Some(2)), Some(2));
    }

    #[test]
    fn unlabelled_tracks_require_the_original_source() {
        let saved = choice(r#"[{"type":"sub","id":1}]"#);
        let tracks = parse_tracks(r#"[{"type":"sub","id":1}]"#);
        assert_eq!(saved.resolve(&tracks, Some(1)), Some(1));
        assert_eq!(saved.resolve(&tracks, None), None);
    }
}
