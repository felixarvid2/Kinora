//! Title comparison for matching. Scores are 0–1; the matcher accepts a
//! candidate only above a threshold, so a wrong match is less likely than no
//! match (which the user can fix).

/// Lowercase, strip accents for common Latin letters, drop punctuation and
/// leading articles, collapse spaces, and spell out "&".
pub fn normalize(title: &str) -> String {
    let mut s = String::with_capacity(title.len());
    for c in title.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' => 's',
            'ž' => 'z',
            'æ' => {
                s.push('a');
                'e'
            }
            '&' => {
                s.push_str(" and ");
                continue;
            }
            // A release name usually drops an apostrophe (`Schindlers.List`),
            // so it joins the word rather than splitting it.
            '\'' | '’' => continue,
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        s.push(c);
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    let words = match words.first() {
        Some(&"the") | Some(&"a") | Some(&"an") if words.len() > 1 => &words[1..],
        _ => &words[..],
    };
    words.join(" ")
}

/// Similarity of two titles: 1.0 when equal after normalisation, otherwise
/// based on shared words (Sørensen–Dice over word sets), with a bonus when one
/// title contains the other (e.g. a subtitle was dropped from a file name).
pub fn title_similarity(a: &str, b: &str) -> f64 {
    let (na, nb) = (normalize(a), normalize(b));
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    let wa: std::collections::HashSet<&str> = na.split(' ').collect();
    let wb: std::collections::HashSet<&str> = nb.split(' ').collect();
    let shared = wa.intersection(&wb).count() as f64;
    let dice = 2.0 * shared / (wa.len() + wb.len()) as f64;
    // Whole-word prefix only: "Heat" must not count as part of "Heathers".
    let prefix = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(' '))
    };
    let contains = prefix(&na, &nb) || prefix(&nb, &na);
    if contains { dice.max(0.8) } else { dice }
}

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
}
