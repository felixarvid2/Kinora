//! Countries in show names: `The Office (US)` and `The Office (UK)` are two
//! shows that providers both call `The Office`.

/// Countries people put after a show's name, as they write them, with the
/// ISO 3166 code. The first ones are also common without brackets
/// (`The.Office.US.S01E01`); the others are words or languages then.
const BARE: [(&str, &str); 7] = [
    ("US", "US"),
    ("USA", "US"),
    ("UK", "GB"),
    ("GB", "GB"),
    ("AU", "AU"),
    ("CA", "CA"),
    ("NZ", "NZ"),
];
const BRACKETED: [(&str, &str); 14] = [
    ("BE", "BE"),
    ("DE", "DE"),
    ("DK", "DK"),
    ("ES", "ES"),
    ("FI", "FI"),
    ("FR", "FR"),
    ("IE", "IE"),
    ("IN", "IN"),
    ("IT", "IT"),
    ("JP", "JP"),
    ("KR", "KR"),
    ("NL", "NL"),
    ("NO", "NO"),
    ("SE", "SE"),
];

/// The country a word names: `(US)`, `[UK]` or, for the common ones, `US`.
/// Gives how it is written and its ISO code. Only capitals count.
pub fn country(word: &str) -> Option<(&'static str, &'static str)> {
    let bracketed = [('(', ')'), ('[', ']')]
        .iter()
        .find_map(|(open, close)| word.strip_prefix(*open)?.strip_suffix(*close));
    let known = |list: &[(&'static str, &'static str)], w: &str| {
        list.iter().find(|(name, _)| *name == w).copied()
    };
    match bracketed {
        Some(w) => known(&BARE, w).or_else(|| known(&BRACKETED, w)),
        None => known(&BARE, word),
    }
}

/// A title without the country at its end, and the country's ISO code.
/// `This Is Us` and `THIS IS US` are titles.
pub fn split_country(title: &str) -> Option<(&str, &'static str)> {
    let (bare, last) = title.trim().rsplit_once(' ')?;
    let (_, code) = country(last)?;
    let bare = bare.trim_end();
    let shouted = !last.starts_with(['(', '[']) && !bare.chars().any(char::is_lowercase);
    (!bare.is_empty() && !shouted).then_some((bare, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countries_at_the_end_of_a_title() {
        for (title, expected) in [
            ("The Office (US)", Some(("The Office", "US"))),
            ("The Office UK", Some(("The Office", "GB"))),
            ("Ghosts [AU]", Some(("Ghosts", "AU"))),
            ("The Bridge (SE)", Some(("The Bridge", "SE"))),
            ("The Bridge SE", None),
            ("This Is Us", None),
            ("THIS IS US", None),
            ("US", None),
            ("(US)", None),
            ("The Office", None),
            ("Ghosts (us)", None),
        ] {
            assert_eq!(split_country(title), expected, "{title}");
        }
    }
}
