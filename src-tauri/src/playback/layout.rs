//! Private comparison data for a catalogue checkpoint. Never store titles,
//! chapter labels, paths or transient URLs in the layout.
use super::{LoadOptions, StreamReplay, StreamSource};

#[derive(Default, Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Layout {
    pub edition: u16,
    pub chapters: Vec<f64>,
}

fn flags(name: &str) -> u16 {
    let path = name.split(['?', '#']).next().unwrap_or_default();
    let file = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .replace("%20", " ");
    let words = file
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let text = format!(
        " {} ",
        words
            .replace("director s cut", "directors cut")
            .replace("director cut", "directors cut")
    );
    [
        "extended",
        "directors cut",
        "theatrical",
        "unrated",
        "final cut",
        "special edition",
        "uncut",
        "remix",
        "imax",
        "uncensored",
        "fan edit",
        "alternate cut",
        "alternate edit",
        "fan cut",
    ]
    .iter()
    .enumerate()
    .fold(0, |mask, (i, label)| {
        mask | (u16::from(text.contains(&format!(" {label} "))) << i)
    })
}

impl Layout {
    fn from_replay(replay: &StreamReplay) -> Self {
        let name = match replay {
            StreamReplay::Direct { url } => url,
            StreamReplay::Debrid { filename, .. }
            | StreamReplay::Torrent { filename, .. }
            | StreamReplay::Stremio { filename, .. } => filename,
        };
        Self {
            edition: flags(name),
            ..Self::default()
        }
    }

    pub fn from_source(source: &StreamSource) -> Self {
        // A downloaded file can retain a replay descriptor for another cut.
        if !std::path::Path::new(source.url()).is_absolute()
            && let Some(replay) = source.replay()
        {
            return Self::from_replay(replay);
        }
        Self {
            edition: flags(source.url()),
            ..Self::default()
        }
    }

    pub fn previous(json: Option<&str>, replay: Option<&StreamReplay>) -> Option<Self> {
        json.and_then(|s| serde_json::from_str(s).ok())
            .or_else(|| replay.map(Self::from_replay))
    }

    pub fn compare(&self, source: &StreamSource, options: &mut LoadOptions) {
        options.edition_changed = self.edition != Self::from_source(source).edition;
        options.resume_chapters.clone_from(&self.chapters);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_legacy_checkpoints_with_selected_cut_without_leaking_the_path() {
        let old = StreamReplay::Direct {
            url: "https://films.test/Extended/title.Theatrical.mp4".into(),
        };
        let mut layout = Layout::previous(None, Some(&old)).unwrap();
        layout.chapters = vec![0., 120.];
        let saved = serde_json::to_string(&layout).unwrap();
        assert!(!saved.contains("title"));
        let mut options = LoadOptions::default();
        Layout::previous(Some(&saved), None).unwrap().compare(
            &StreamSource::Direct("/local/title.Extended.mkv".into(), Some(old)),
            &mut options,
        );
        assert!(options.edition_changed);
        assert_eq!(options.resume_chapters, vec![0., 120.]);
        assert_eq!(
            flags("film.Director’s_Cut.mkv"),
            flags("film.directors%20cut.mp4")
        );
        assert_ne!(flags("film.Director’s_Cut.mkv"), 0);
        assert_eq!(flags("https://a/extended/movie.mp4?token=imax"), 0);
    }
}
