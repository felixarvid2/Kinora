//! Explicit episode markers in the selected file take precedence over
//! a provider's filename hint, the size of the file or a shared pack name.

use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
}

impl Episode {
    pub fn from_location(location: &str) -> Option<Self> {
        let mut parts = location.strip_prefix("kinora-stream://v1/")?.split('/');
        if parts.next()?.is_empty() || parts.next()? != "series" || parts.next()?.is_empty() {
            return None;
        }
        let season = parts.next()?.parse().ok()?;
        let number = parts.next()?.parse().ok()?;
        parts.next().is_none().then_some(Self { season, number })
    }

    /// None means unknown. A single video or an exact selection can still
    /// be valid when the filename contains no season and episode number.
    pub fn matches_filename(self, name: &str) -> Option<bool> {
        static MARKER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)(?:^|[^a-z0-9])(?:s(?:eason)?[ ._-]*([0-9]{1,3})[ ._-]*e(?:pisode)?[ ._-]*|([0-9]{1,2})x)",
                r"([0-9]{1,4})((?:e[0-9]{1,4})*)(?:-e?([0-9]{1,4}))?(?:[^a-z0-9]|$)"
            ))
            .unwrap()
        });
        // Never apply the folder name of the pack to each file inside it.
        let file = name.rsplit(['/', '\\']).next()?;
        let groups = MARKER.captures(file)?;
        let season: u32 = groups
            .get(1)
            .or_else(|| groups.get(2))?
            .as_str()
            .parse()
            .ok()?;
        let first: u32 = groups[3].parse().ok()?;
        let mut included = self.number == first;
        let mut last = first;
        for extra in groups[4].split(['e', 'E']).skip(1) {
            last = extra.parse().ok()?;
            included |= self.number == last;
        }
        if let Some(end) = groups.get(5) {
            // A bare year or resolution after '-' is not an episode range.
            let number: u32 = end.as_str().parse().ok()?;
            let explicit = file[..end.start()].ends_with(['e', 'E']);
            included |=
                (explicit || end.as_str().len() <= 2) && (last..=number).contains(&self.number);
        }
        Some(season == self.season && included)
    }

    pub fn matches_url(self, url: &str) -> Option<bool> {
        let path = url.split(['?', '#']).next()?;
        let file = percent_encoding::percent_decode_str(path.rsplit('/').next()?)
            .decode_utf8()
            .ok()?;
        self.matches_filename(&file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_only_explicit_mismatches() {
        let episode = Episode::from_location("kinora-stream://v1/demo/series/tt12345/1/2").unwrap();
        for name in [
            "pack.S01E01/Show.S1E2.mkv",
            "Show.1x02.mkv",
            "Show Season 1 Episode 02.mkv",
            "Show.S01E01E02.mp4",
            "S01E01-E03.mkv",
            "S01E01-02.mkv",
        ] {
            assert_eq!(episode.matches_filename(name), Some(true), "{name}");
        }
        for name in [
            "S01E020.mkv",
            "S01E01.2160p.mp4",
            "Show.s02e02.mkv",
            "Show.Season.2.Episode.02.mkv",
            "S01E01-1080p.mkv",
            "Show_1x03.mp4",
            "S01E01E03.mkv",
        ] {
            assert_eq!(episode.matches_filename(name), Some(false), "{name}");
        }
        for name in [
            "1920x1080.mkv",
            "Show.S01E03/clip.mp4",
            "Show.2020.5.1.x265.mkv",
        ] {
            assert_eq!(episode.matches_filename(name), None, "{name}");
        }
        assert_eq!(
            episode.matches_url("https://cdn.invalid/Show%20S01E03.mp4?token=S01E02"),
            Some(false)
        );
        assert_eq!(
            episode.matches_url("https://cdn.invalid/movie?title=S01E03"),
            None
        );
        assert!(Episode::from_location("kinora-stream://v1/demo/movie/title").is_none());
        assert!(Episode::from_location("kinora-stream://v1/demo/series/title").is_none());
        assert!(Episode::from_location("kinora-stream://v1/demo/series/title/1/2/3").is_none());
    }
}
