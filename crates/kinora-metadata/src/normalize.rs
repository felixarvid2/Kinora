//! Title comparison for matching. Scores are 0–1; the matcher accepts a
//! candidate only above a threshold, so a wrong match is less likely than no
//! match (which the user can fix).

use kinora_core::country::split_country;
use unicode_normalization::UnicodeNormalization;

/// Lowercase, strip accents, drop punctuation and leading English articles
/// (also the sorted form `Matrix, The`), collapse spaces, and spell out "&".
/// Accents may be separate characters, as macOS stores file names.
pub fn normalize(title: &str) -> String {
    let title = match title.rsplit_once(',') {
        Some((head, tail)) if is_english_article(&tail.trim().to_lowercase()) => head,
        _ => title,
    };
    let mut s = String::with_capacity(title.len());
    for c in title.chars().flat_map(char::to_lowercase) {
        match c {
            // `Alien³` is the third one, not a word of its own.
            '¹' | '²' | '³' => s.push(' '),
            '&' => {
                s.push_str(" and ");
                continue;
            }
            // A release name usually drops an apostrophe (`Schindlers.List`),
            // so it joins the word rather than splitting it.
            '\'' | '’' | '‘' | 'ʼ' | '`' | '´' => continue,
            _ => {}
        }
        for c in std::iter::once(c).nfkd() {
            match c {
                // Letters Unicode does not take apart.
                'ø' => s.push('o'),
                'ł' => s.push('l'),
                'đ' | 'ð' => s.push('d'),
                'ı' => s.push('i'),
                'æ' => s.push_str("ae"),
                'œ' => s.push_str("oe"),
                'ß' => s.push_str("ss"),
                'þ' => s.push_str("th"),
                // The accents themselves.
                '\u{300}'..='\u{36f}' => {}
                c if c.is_alphanumeric() => s.push(c),
                _ => s.push(' '),
            }
        }
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    let words = match words.first() {
        Some(first) if words.len() > 1 && is_english_article(first) => &words[1..],
        _ => &words[..],
    };
    words.join(" ")
}

fn is_english_article(word: &str) -> bool {
    matches!(word, "the" | "a" | "an")
}

/// Leading articles in Swedish, German and French. Several are English words
/// too (`Die Hard`), so [`normalize`] keeps them.
const FOREIGN_ARTICLES: [&str; 15] = [
    "den", "det", "de", "en", "ett", "der", "die", "das", "ein", "eine", "le", "la", "les", "un",
    "une",
];

const NUMBER_WORDS: [&str; 12] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve",
];
const ROMAN: [&str; 20] = [
    "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv", "xv",
    "xvi", "xvii", "xviii", "xix", "xx",
];

/// A normalised title with its numbers as digits (`Rocky II`, `Part Two`,
/// `Twelve Monkeys`) and "and" in one language, for comparing.
fn comparable(title: &str) -> String {
    let normal = normalize(title);
    let words: Vec<&str> = normal.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for (i, w) in words.iter().enumerate() {
        let index = |list: &[&str]| list.iter().position(|x| x == w).map(|n| n + 1);
        // A single letter is a number at the end or after "part"; `X-Men`,
        // `I, Robot` and `Batman v Superman` are left alone.
        let numeral = i > 0
            && (w.len() > 1
                || i + 1 == words.len()
                || matches!(
                    words[i - 1],
                    "part" | "chapter" | "episode" | "volume" | "vol"
                ));
        out.push(
            match index(&NUMBER_WORDS).or_else(|| index(&ROMAN).filter(|_| numeral)) {
                Some(n) => n.to_string(),
                None if i > 0 && matches!(*w, "och" | "og" | "und" | "et") => "and".into(),
                None => w.to_string(),
            },
        );
    }
    out.join(" ")
}

/// Similarity of two titles: 1.0 when equal after normalisation (spaces
/// aside, so `WALL·E` is `WALLE`), otherwise based on shared words
/// (Sørensen–Dice over word sets), with a bonus when one title contains the
/// other (e.g. a subtitle was dropped from a file name). Titles with
/// different numbers are different films, however much else they share.
pub fn title_similarity(a: &str, b: &str) -> f64 {
    let (na, nb) = (comparable(a), comparable(b));
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na.replace(' ', "") == nb.replace(' ', "") {
        return 1.0;
    }
    let wa: std::collections::BTreeSet<&str> = na.split(' ').collect();
    let wb: std::collections::BTreeSet<&str> = nb.split(' ').collect();
    let shared = wa.intersection(&wb).count() as f64;
    let dice = 2.0 * shared / (wa.len() + wb.len()) as f64;
    let is_number = |w: &&&str| w.bytes().all(|b| b.is_ascii_digit());
    let numbers_a: Vec<&&str> = wa.iter().filter(is_number).collect();
    let numbers_b: Vec<&&str> = wb.iter().filter(is_number).collect();
    if !numbers_a.is_empty() && !numbers_b.is_empty() && numbers_a != numbers_b {
        return dice.min(DIFFERENT_NUMBERS);
    }
    // Whole-word prefix only: "Heat" must not count as part of "Heathers".
    let prefix = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(' '))
    };
    // `Miserables` for `Les Misérables`; as uncertain as a dropped subtitle,
    // since `Hard` is not `Die Hard`.
    let bare = |s: &str| match s.split_once(' ') {
        Some((first, rest)) if FOREIGN_ARTICLES.contains(&first) => rest.to_string(),
        _ => s.to_string(),
    };
    let contains = prefix(&na, &nb) || prefix(&nb, &na) || bare(&na) == bare(&nb);
    if contains {
        dice.max(PARTIAL_TITLE)
    } else {
        dice
    }
}

/// One title is part of the other: enough only together with the right year.
const PARTIAL_TITLE: f64 = 0.8;
/// Not enough even with the right year.
const DIFFERENT_NUMBERS: f64 = 0.6;

/// Overall score for a candidate: title similarity, adjusted by the year
/// (exact +, off by one neutral, further off −, unknown neutral).
pub fn score(query_title: &str, query_year: Option<i64>, title: &str, year: Option<i64>) -> f64 {
    let mut s = title_similarity(query_title, title);
    if let (Some(q), Some(y)) = (query_year, year) {
        match (q - y).abs() {
            0 => s += 0.1,
            1 => {}
            _ => s -= 0.35,
        }
    }
    s.clamp(0.0, 1.1)
}

/// [`score`] for a show, which may name its country: `The Office (US)` in
/// files is `The Office` from the US at the provider. The country has to be
/// the right one, like a year.
pub fn score_show(
    query_title: &str,
    query_year: Option<i64>,
    title: &str,
    year: Option<i64>,
    country: Option<&str>,
) -> f64 {
    let whole = score(query_title, query_year, title, year);
    let Some((bare, asked)) = split_country(query_title) else {
        return whole;
    };
    // The provider may have the country in the title as well, or instead.
    if split_country(title).is_some_and(|(_, c)| c == asked) {
        return whole;
    }
    match country {
        Some(c) if c.eq_ignore_ascii_case(asked) => whole.max(score(bare, query_year, title, year)),
        Some(_) => (whole - WRONG_COUNTRY).max(0.0),
        None => whole,
    }
}

const WRONG_COUNTRY: f64 = 0.35;

/// Accept automatic matches at or above this score.
pub const ACCEPT: f64 = 0.85;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises() {
        assert_eq!(
            normalize("The Lord of the Rings: The Two Towers"),
            "lord of the rings the two towers"
        );
        assert_eq!(normalize("Amélie"), "amelie");
        assert_eq!(normalize("Law & Order"), "law and order");
        assert_eq!(normalize("Ocean's Eleven"), "oceans eleven");
        assert_eq!(normalize("Schindlers List"), "schindlers list");
        assert_eq!(normalize("A"), "a");
    }

    #[test]
    fn similarity() {
        assert_eq!(title_similarity("The Matrix", "Matrix"), 1.0);
        assert!(title_similarity("Star Wars", "Star Wars: Episode IV – A New Hope") >= 0.8);
        assert!(title_similarity("Heat", "Heathers") < 0.5);
        assert_eq!(title_similarity("Oceans Eleven", "Ocean's Eleven"), 1.0);
        assert_eq!(title_similarity("Pans Labyrinth", "Pan's Labyrinth"), 1.0);
        assert_eq!(title_similarity("", "x"), 0.0);
    }

    #[test]
    fn year_matters() {
        let remake = score("Dune", Some(2021), "Dune", Some(1984));
        let right = score("Dune", Some(2021), "Dune", Some(2021));
        assert!(right >= ACCEPT && remake < ACCEPT, "{right} {remake}");
        assert!(
            score("Dune", None, "Dune", Some(1984)) >= ACCEPT,
            "no year in the file name: title decides"
        );
    }

    #[test]
    fn normalises_every_kind_of_title() {
        for (title, expected) in [
            // Leading articles: English ones go, others may be words.
            ("The Matrix", "matrix"),
            ("A Star Is Born", "star is born"),
            ("An Education", "education"),
            ("Matrix, The", "matrix"),
            ("The The", "the"),
            ("Die Hard", "die hard"),
            ("Das Boot", "das boot"),
            ("Den goda viljan", "den goda viljan"),
            ("Les Misérables", "les miserables"),
            // Punctuation and "&".
            ("Fast & Furious", "fast and furious"),
            ("Face/Off", "face off"),
            ("  Mad   Max: Fury Road!  ", "mad max fury road"),
            (
                "Mission: Impossible – Fallout",
                "mission impossible fallout",
            ),
            ("L’Avventura", "lavventura"),
            ("...", ""),
            // Diacritics and letters without a plain base.
            ("Så som i himmelen", "sa som i himmelen"),
            ("Ne\u{301}nette et Boni", "nenette et boni"),
            ("Skřivánci na niti", "skrivanci na niti"),
            ("Człowiek z żelaza", "czlowiek z zelaza"),
            ("Straße", "strasse"),
            ("Œuvre", "oeuvre"),
            ("Børning", "borning"),
            ("Ağır Roman", "agir roman"),
            ("Alien³", "alien 3"),
            ("七人の侍", "七人の侍"),
        ] {
            assert_eq!(normalize(title), expected, "{title}");
        }
    }

    #[test]
    fn the_same_title_written_differently() {
        for (a, b) in [
            ("Rocky II", "Rocky 2"),
            ("Rocky V", "Rocky 5"),
            ("Dune Part 2", "Dune: Part Two"),
            ("12 Monkeys", "Twelve Monkeys"),
            ("Oceans 11", "Ocean's Eleven"),
            (
                "Star Wars Episode 4 A New Hope",
                "Star Wars: Episode IV – A New Hope",
            ),
            ("Alien 3", "Alien³"),
            ("Law and Order", "Law & Order"),
            ("Asterix et Obelix", "Astérix & Obélix"),
            ("Hans och Greta", "Hans & Greta"),
            ("WALLE", "WALL·E"),
            ("Spiderman", "Spider-Man"),
            ("L Auberge Espagnole", "L'Auberge espagnole"),
            ("Schindler s List", "Schindler's List"),
            ("Cafe Society", "Cafe\u{301} Society"),
            ("Lord of the Rings, The", "The Lord of the Rings"),
        ] {
            assert_eq!(title_similarity(a, b), 1.0, "{a} / {b}");
            assert_eq!(title_similarity(b, a), 1.0, "{b} / {a}");
        }
    }

    #[test]
    fn part_of_a_title_needs_the_right_year() {
        for (file, title) in [
            ("Star Wars", "Star Wars: Episode IV – A New Hope"),
            ("Birdman", "Birdman or (The Unexpected Virtue of Ignorance)"),
            ("Rocky", "Rocky II"),
            ("Boot", "Das Boot"),
            ("Miserables", "Les Misérables"),
            ("Goda viljan", "Den goda viljan"),
            ("Hard", "Die Hard"),
        ] {
            let right = score(file, Some(1980), title, Some(1980));
            assert!(right >= ACCEPT, "{file} / {title}: {right}");
            for (asked, found) in [(None, Some(1980)), (Some(1980), Some(1990))] {
                let s = score(file, asked, title, found);
                assert!(s < ACCEPT, "{file} {asked:?} / {title} {found:?}: {s}");
            }
        }
    }

    #[test]
    fn different_films_are_not_accepted_even_in_the_same_year() {
        for (a, b) in [
            ("Rocky II", "Rocky III"),
            (
                "Harry Potter and the Deathly Hallows Part 1",
                "Harry Potter and the Deathly Hallows: Part 2",
            ),
            ("Kill Bill Vol 1", "Kill Bill: Vol. 2"),
            ("Dune Part One", "Dune: Part Two"),
            ("21 Jump Street", "22 Jump Street"),
            ("Heat", "Heathers"),
            ("The Two Towers", "The Two Popes"),
            ("X-Men", "Men"),
            ("Alien", "Aliens"),
        ] {
            let s = score(a, Some(2010), b, Some(2010));
            assert!(s < ACCEPT, "{a} / {b}: {s}");
        }
    }

    #[test]
    fn a_country_in_the_name_picks_the_version() {
        let us = |asked: &str| score_show(asked, None, "The Office", Some(2005), Some("US"));
        let uk = |asked: &str| score_show(asked, None, "The Office", Some(2001), Some("GB"));
        for asked in ["The Office (US)", "The Office US"] {
            assert!(us(asked) >= ACCEPT, "{asked}: {}", us(asked));
            assert!(uk(asked) < ACCEPT, "{asked}: {}", uk(asked));
        }
        assert!(uk("The Office (UK)") >= ACCEPT && us("The Office (UK)") < ACCEPT);
        // The provider has it in the title.
        assert!(score_show("Ghosts (US)", None, "Ghosts (US)", None, None) >= ACCEPT);
        assert!(score_show("Ghosts (US)", None, "Ghosts US", None, Some("US")) >= ACCEPT);
        // Country unknown: as uncertain as before.
        assert!(score_show("The Office (US)", None, "The Office", None, None) < ACCEPT);
        // Even with the right year the wrong country is not taken.
        assert!(score_show("Ghosts (US)", Some(2021), "Ghosts", Some(2021), Some("GB")) < ACCEPT);
    }
}
