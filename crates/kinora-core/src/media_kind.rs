//! Classification of files and libraries.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// What a single file contains, judged from its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Video,
    Audio,
    Subtitle,
    Image,
}

const VIDEO: &[&str] = &[
    "mp4", "m4v", "mkv", "avi", "mov", "webm", "flv", "mpg", "mpeg", "mpe", "m2v", "ts", "m2ts",
    "mts", "wmv", "asf", "ogv", "3gp", "3g2", "vob", "divx", "rm", "rmvb", "f4v", "mxf", "y4m",
];
const AUDIO: &[&str] = &[
    "mp3", "flac", "wav", "aac", "m4a", "ogg", "oga", "opus", "wma", "alac", "aiff", "aif", "ape",
    "wv", "mka", "ac3", "dts", "mpc", "tta", "dsf", "dff",
];
const SUBTITLE: &[&str] = &[
    "srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "sbv", "ttml",
];
const IMAGE: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp", "tbn"];

impl MediaKind {
    /// Classify a path by extension (case-insensitive).
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::from_extension(&ext)
    }

    /// Classify a lowercase extension without the leading dot.
    pub fn from_extension(ext: &str) -> Option<Self> {
        if VIDEO.contains(&ext) {
            Some(Self::Video)
        } else if AUDIO.contains(&ext) {
            Some(Self::Audio)
        } else if SUBTITLE.contains(&ext) {
            Some(Self::Subtitle)
        } else if IMAGE.contains(&ext) {
            Some(Self::Image)
        } else {
            None
        }
    }

    /// True for files the player can open directly.
    pub fn is_playable(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }

    /// File-dialog filter extensions for playable media.
    pub fn playable_extensions() -> impl Iterator<Item = &'static str> {
        VIDEO.iter().chain(AUDIO.iter()).copied()
    }
}

/// The kind of content a library folder holds; it decides how files are
/// identified and which metadata providers are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    Movies,
    Tv,
    Anime,
    Music,
    HomeVideos,
    Other,
}

impl LibraryKind {
    pub const ALL: [Self; 6] = [
        Self::Movies,
        Self::Tv,
        Self::Anime,
        Self::Music,
        Self::HomeVideos,
        Self::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Tv => "tv",
            Self::Anime => "anime",
            Self::Music => "music",
            Self::HomeVideos => "home_videos",
            Self::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Which file kinds a library of this type indexes.
    pub fn accepts(self, kind: MediaKind) -> bool {
        match self {
            Self::Music => kind == MediaKind::Audio,
            _ => kind == MediaKind::Video,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_extensions_case_insensitively() {
        assert_eq!(
            MediaKind::from_path(Path::new("/a/Movie.MKV")),
            Some(MediaKind::Video)
        );
        assert_eq!(
            MediaKind::from_path(Path::new("song.flac")),
            Some(MediaKind::Audio)
        );
        assert_eq!(
            MediaKind::from_path(Path::new("film.en.srt")),
            Some(MediaKind::Subtitle)
        );
        assert_eq!(MediaKind::from_path(Path::new("readme.txt")), None);
        assert_eq!(MediaKind::from_path(Path::new("noext")), None);
    }

    #[test]
    fn library_kind_round_trips() {
        for k in LibraryKind::ALL {
            assert_eq!(LibraryKind::parse(k.as_str()), Some(k));
        }
        assert!(LibraryKind::Music.accepts(MediaKind::Audio));
        assert!(!LibraryKind::Movies.accepts(MediaKind::Audio));
    }
}
