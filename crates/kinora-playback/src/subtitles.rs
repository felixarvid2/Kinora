//! mpv numbers tracks per file. A replacement encode may reorder them or
//! insert a commentary track at the old index.
use crate::{PlaybackSnapshot, Track, TrackKind};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Language {
    codes: Vec<String>,
    en: String,
    sv: String,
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

// Prefer an explicit language tag. Only use unambiguous title prefixes,
// never the movie name or an arbitrary word from an external path.
pub(crate) fn title_language(title: Option<&str>) -> Option<String> {
    let title = label(title)?.trim_start_matches('[').to_lowercase();
    let prefix = title
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .next()?;
    if group(prefix).is_some() {
        return Some(canonical(prefix));
    }
    LANGUAGES
        .iter()
        .flat_map(|lang| [&lang.en, &lang.sv].map(|name| (lang, name)))
        .filter(|(_, name)| {
            title
                .strip_prefix(&name.to_lowercase())
                .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        })
        .max_by_key(|(_, name)| name.len())
        .map(|(lang, _)| lang.codes[0].clone())
}

fn canonical(tag: &str) -> String {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    if let Some(language) = group(&tag) {
        return language.codes[0].clone();
    }
    if let Some((base, rest)) = tag.split_once('-')
        && let Some(language) = group(base)
    {
        return format!("{}-{rest}", language.codes[0]);
    }
    tag
}

// Accept the unqualified language if the original variant is unavailable.
// Never infer that two different, explicitly tagged variants are the same.
fn compatible(a: &str, b: &str) -> bool {
    a == b
        || a.split_once('-').is_some_and(|(base, _)| base == b)
        || b.split_once('-').is_some_and(|(base, _)| base == a)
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
    #[serde(default)]
    hearing_impaired: bool,
    external: bool,
    file: Option<String>,
}

fn label(value: Option<&str>) -> Option<&str> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains("://"))
}

fn local_file(track: &Track) -> Option<&str> {
    let path = track.external_filename.as_deref()?;
    (track.external && !path.contains("://") && std::path::Path::new(path).is_absolute())
        .then_some(path)
}

// Some muxers keep accessibility information only in the track title.
// Match whole words so an unrelated name cannot set a flag.
pub(crate) fn variant(title: Option<&str>, forced: bool, sdh: bool) -> (bool, bool) {
    let mut flags = (forced, sdh);
    if let Some(title) = label(title) {
        let words = title.to_lowercase().replace(['-', '_', '.'], " ");
        flags.1 |= words.contains("hearing impaired")
            || words.contains("closed captions")
            || words.contains("hörselskadade");
        flags.0 |= words.contains("signs & songs")
            || words.contains("signs and songs")
            || words.contains("foreign parts only");
        for word in title.split(|c: char| !c.is_alphanumeric()) {
            flags.0 |= word.eq_ignore_ascii_case("forced");
            flags.1 |= word.eq_ignore_ascii_case("sdh") || word.eq_ignore_ascii_case("cc");
        }
    }
    flags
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
            hearing_impaired: track.hearing_impaired,
            external: track.external,
            file: local_file(track).map(str::to_owned),
        })
    }

    /// The file name is a match hint only. Never open a path supplied by a
    /// checkpoint. The caller has already added the known subtitle files.
    pub fn resolve(&self, tracks: &[Track], same_source_id: Option<i64>) -> Option<i64> {
        let subs = || tracks.iter().filter(|t| t.kind == TrackKind::Subtitle);
        if self.external
            && let Some(file) = &self.file
            && let Some(track) = subs().find(|t| local_file(t) == Some(file))
        {
            return Some(track.id);
        }
        // Interpret old checkpoints too, without changing their serialized form.
        let (forced, sdh) = variant(self.title.as_deref(), self.forced, self.hearing_impaired);
        let saved_language = self
            .language
            .clone()
            .or_else(|| title_language(self.title.as_deref()));
        let mut best = None;
        for track in subs() {
            let (candidate_forced, candidate_sdh) =
                variant(track.title.as_deref(), track.forced, track.hearing_impaired);
            if candidate_forced != forced {
                continue;
            }
            let language = label(track.language.as_deref()).map(canonical);
            let name = label(track.title.as_deref());
            let title_matches = self
                .title
                .as_deref()
                .is_some_and(|s| name.is_some_and(|v| s.eq_ignore_ascii_case(v)));
            let id_matches = !self.external && !track.external && same_source_id == Some(track.id);
            if let Some(saved) = &saved_language {
                if !language
                    .as_deref()
                    .is_some_and(|lang| compatible(saved, lang))
                {
                    continue;
                }
            } else if !title_matches && !id_matches {
                continue;
            }
            let rank = (
                sdh == candidate_sdh,
                saved_language == language,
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
    fn preserve_accessibility_flags_and_prefer_an_exact_language_variant() {
        let saved = choice(r#"[{"type":"sub","id":1,"lang":"swe_SE","hearing-impaired":true}]"#);
        let tracks = parse_tracks(
            r#"[
                {"type":"sub","id":1,"lang":"sv-SE"},
                {"type":"sub","id":2,"lang":"sv-FI","hearing-impaired":true},
                {"type":"sub","id":3,"lang":"swe","hearing-impaired":true},
                {"type":"sub","id":4,"lang":"sv-SE","hearing-impaired":true}
            ]"#,
        );
        assert_eq!(saved.resolve(&tracks, None), Some(4));
        assert_eq!(saved.resolve(&tracks[..3], None), Some(3));
        assert_eq!(saved.resolve(&tracks[1..2], None), None);
        assert_eq!(saved.resolve(&tracks[..1], None), Some(1));
    }

    #[test]
    fn track_titles_and_container_flags_are_interchangeable() {
        let saved = choice(r#"[{"type":"sub","id":1,"lang":"eng","title":"English [SDH]"}]"#);
        let tracks = parse_tracks(
            r#"[
                {"type":"sub","id":1,"lang":"en","title":"English Forced"},
                {"type":"sub","id":2,"lang":"en","title":"English"},
                {"type":"sub","id":3,"lang":"en","hearing-impaired":true}
            ]"#,
        );
        assert_eq!(saved.resolve(&tracks, None), Some(3));
        assert_eq!(saved.resolve(&tracks[..2], None), Some(2));
        assert_eq!(saved.resolve(&tracks[..1], None), None);
        let forced = choice(r#"[{"type":"sub","id":1,"lang":"eng","forced":true}]"#);
        assert_eq!(forced.resolve(&tracks, None), Some(1));
    }

    #[test]
    fn title_only_tracks_and_external_suffixes_keep_their_variant() {
        let saved =
            choice(r#"[{"type":"sub","id":1,"lang":"und","title":"Svenska (Hearing Impaired)"}]"#);
        let tracks = parse_tracks(
            r#"[
            {"type":"sub","id":1,"lang":"sv","title":"Signs & Songs"},
            {"type":"sub","id":2,"title":"Swedish"},
            {"type":"sub","id":3,"external":true,"external-filename":"/media/show.swe.sdh.srt"},
            {"type":"sub","id":4,"title":"Brazilian Portuguese [CC]"},
            {"type":"sub","id":5,"title":"Englishman"},
            {"type":"sub","id":6,"lang":"en","title":"Svenska"}
        ]"#,
        );
        assert!(tracks[0].forced && tracks[2].hearing_impaired);
        assert_eq!(saved.resolve(&tracks, None), Some(3));
        assert_eq!(saved.resolve(&tracks[..2], None), Some(2));
        assert_eq!(tracks[3].language.as_deref(), Some("pt-BR"));
        assert_eq!(tracks[4].language, None);
        assert_eq!(tracks[5].language.as_deref(), Some("en"));
    }

    #[test]
    fn never_save_remote_subtitle_urls_or_signed_track_titles() {
        let saved = choice(
            r#"[{"type":"sub","id":1,"external":true,
            "title":"https://example.org/private","external-filename":"https://example.org/private.srt?key=123"}]"#,
        );
        assert!(saved.file.is_none());
        assert!(saved.title.is_none());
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
