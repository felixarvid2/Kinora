//! Shared, narrow wire format. Never accept a source URL, title, filename,
//! arbitrary provider, HTTP header, credential or local track number.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Device {
    Android,
    AndroidTv,
    Linux,
    Desktop,
    LivingRoomTv,
    BedroomTv,
    Phone,
    Laptop,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Track {
    pub language: String,
    pub role: Option<String>,
    #[serde(default)]
    pub dubbed: bool,
    pub forced: bool,
    pub sdh: bool,
}

impl Track {
    fn valid(&self) -> bool {
        let mut parts = self.language.split('-');
        let base = parts.next().unwrap_or_default();
        (2..=3).contains(&base.len())
            && base.bytes().all(|c| c.is_ascii_lowercase())
            && self.language.len() <= 16
            && parts
                .all(|s| (2..=8).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric()))
            && matches!(
                self.role.as_deref(),
                None | Some("main" | "description" | "commentary")
            )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Media {
    pub catalogue: Option<String>,
    pub item: Option<i64>,
    pub edition: u16,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub paused: bool,
    pub audio: Option<Track>,
    pub subtitle: Option<Track>,
    pub secondary: Option<Track>,
    pub audio_delay_ms: i32,
    pub subtitle_delay_ms: i32,
}

impl Media {
    pub fn valid(&self) -> bool {
        let identity = match (&self.catalogue, self.item) {
            (Some(key), None) => key.len() <= 180 && crate::portable_catalogue_key(key),
            (None, Some(id)) => (1..=9_007_199_254_740_991).contains(&id),
            _ => false,
        };
        identity
            && self.edition < (1 << 14)
            && self.position_ms < self.duration_ms
            && self.duration_ms <= 604_800_000
            && self.audio_delay_ms.unsigned_abs() <= 600_000
            && self.subtitle_delay_ms.unsigned_abs() <= 600_000
            && [&self.audio, &self.subtitle, &self.secondary]
                .into_iter()
                .flatten()
                .all(Track::valid)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Poll {
        device: Device,
        available: bool,
        catalogue: bool,
    },
    Offer {
        target: String,
        media: Box<Media>,
    },
    Status {
        id: String,
    },
    Ready {
        id: String,
    },
    Commit {
        id: String,
        position_ms: u64,
        paused: bool,
    },
    Take {
        id: String,
    },
    Finish {
        id: String,
    },
    Cancel {
        id: String,
    },
}

impl Action {
    pub fn valid(&self) -> bool {
        let key = match self {
            Self::Poll { .. } => return true,
            Self::Offer { target, media } if media.valid() => target,
            Self::Offer { .. } => return false,
            Self::Status { id }
            | Self::Ready { id }
            | Self::Commit { id, .. }
            | Self::Take { id }
            | Self::Finish { id }
            | Self::Cancel { id } => id,
        };
        key.len() == 22
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    }
}
