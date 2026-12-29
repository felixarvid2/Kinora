//! ISO 639 aliases shared by the client and the server.
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Language {
    pub codes: Vec<String>,
    pub en: String,
    pub sv: String,
}
pub static LANGUAGES: std::sync::LazyLock<Vec<Language>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("subtitle_languages.json"))
        .expect("valid subtitle language catalogue")
});

pub fn group(tag: &str) -> Option<&'static Language> {
    LANGUAGES
        .iter()
        .find(|l| l.codes.iter().any(|code| code.eq_ignore_ascii_case(tag)))
}

pub fn canonical(tag: &str) -> String {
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
pub fn compatible(a: &str, b: &str) -> bool {
    a == b
        || a.split_once('-').is_some_and(|(base, _)| base == b)
        || b.split_once('-').is_some_and(|(base, _)| base == a)
}
