//! Rows returned by [`crate::Database`]. They serialise to the camelCase JSON
//! the frontend expects.

use kinora_core::LibraryKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub id: i64,
    pub name: String,
    pub kind: LibraryKind,
    pub position: i64,
    pub created_at: i64,
    pub folders: Vec<LibraryFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolder {
    pub id: i64,
    pub library_id: i64,
    pub path: String,
    pub last_scanned_at: Option<i64>,
}

/// Where playback of a location stopped, plus the track choices to restore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPosition {
    pub location: String,
    pub file_id: Option<i64>,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub subtitle_delay_ms: i64,
    pub audio_delay_ms: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub location: String,
    pub title: Option<String>,
    pub file_id: Option<i64>,
    pub item_id: Option<i64>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub position_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub completed: bool,
}
