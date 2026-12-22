//! Collections and playlists.

use std::path::PathBuf;

use kinora_core::m3u::{self, M3uEntry};
use kinora_db::{CollectionSummary, ItemSummary, LocationEntry, PlaylistEntry, PlaylistSummary};
use kinora_playback::QueueEntry;
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::playback::{OpenResult, PlaybackService};
use crate::{AppState, CommandError, CommandResult};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionView {
    collection: CollectionSummary,
    items: Vec<ItemSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistView {
    playlist: PlaylistSummary,
    entries: Vec<PlaylistEntry>,
}

/// The rules of a smart list, checked (see [`kinora_db::parse_rules`]).
fn rules(given: Option<serde_json::Value>) -> CommandResult<Option<kinora_db::ItemQuery>> {
    Ok(given
        .filter(|r| !r.is_null())
        .map(|r| kinora_db::parse_rules(&r))
        .transpose()?)
}

#[tauri::command]
pub async fn list_collections(state: State<'_, AppState>) -> CommandResult<Vec<CollectionSummary>> {
    Ok(state.db.list_collections().await?)
}

#[tauri::command]
pub async fn collection(state: State<'_, AppState>, id: i64) -> CommandResult<CollectionView> {
    Ok(CollectionView {
        collection: state.db.collection(id).await?,
        items: state.db.collection_items(id).await?,
    })
}

/// Create a collection: hand-picked without `filter`, smart with one.
#[tauri::command]
pub async fn create_collection(
    state: State<'_, AppState>,
    name: String,
    description: Option<String>,
    filter: Option<serde_json::Value>,
) -> CommandResult<CollectionSummary> {
    let id = state
        .db
        .create_collection(&name, description.as_deref(), rules(filter)?.as_ref())
        .await?;
    Ok(state.db.collection(id).await?)
}

#[tauri::command]
pub async fn update_collection(
    state: State<'_, AppState>,
    id: i64,
    name: Option<String>,
    description: Option<String>,
    filter: Option<serde_json::Value>,
) -> CommandResult<CollectionSummary> {
    state
        .db
        .update_collection(
            id,
            name.as_deref(),
            description.as_deref(),
            rules(filter)?.as_ref(),
        )
        .await?;
    Ok(state.db.collection(id).await?)
}

#[tauri::command]
pub async fn delete_collection(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.db.delete_collection(id).await?)
}

#[tauri::command]
pub async fn add_to_collection(
    state: State<'_, AppState>,
    id: i64,
    item_ids: Vec<i64>,
) -> CommandResult<usize> {
    Ok(state.db.add_to_collection(id, &item_ids).await?)
}

#[tauri::command]
pub async fn remove_from_collection(
    state: State<'_, AppState>,
    id: i64,
    item_id: i64,
) -> CommandResult<()> {
    Ok(state.db.remove_from_collection(id, item_id).await?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedRef {
    id: i64,
    name: String,
}

#[tauri::command]
pub async fn collections_of_item(
    state: State<'_, AppState>,
    item_id: i64,
) -> CommandResult<Vec<NamedRef>> {
    Ok(state
        .db
        .collections_of_item(item_id)
        .await?
        .into_iter()
        .map(|(id, name)| NamedRef { id, name })
        .collect())
}

#[tauri::command]
pub async fn list_playlists(state: State<'_, AppState>) -> CommandResult<Vec<PlaylistSummary>> {
    Ok(state.db.list_playlists().await?)
}

#[tauri::command]
pub async fn playlist(state: State<'_, AppState>, id: i64) -> CommandResult<PlaylistView> {
    Ok(PlaylistView {
        playlist: state.db.playlist(id).await?,
        entries: state.db.playlist_entries(id).await?,
    })
}

/// Create a playlist: standard without `rules`, smart with them.
#[tauri::command]
pub async fn create_playlist(
    state: State<'_, AppState>,
    name: String,
    rules: Option<serde_json::Value>,
) -> CommandResult<PlaylistSummary> {
    let id = state
        .db
        .create_playlist(&name, self::rules(rules)?.as_ref())
        .await?;
    Ok(state.db.playlist(id).await?)
}

#[tauri::command]
pub async fn update_playlist(
    state: State<'_, AppState>,
    id: i64,
    name: Option<String>,
    rules: Option<serde_json::Value>,
) -> CommandResult<PlaylistSummary> {
    state
        .db
        .update_playlist(id, name.as_deref(), self::rules(rules)?.as_ref())
        .await?;
    Ok(state.db.playlist(id).await?)
}

#[tauri::command]
pub async fn delete_playlist(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.db.delete_playlist(id).await?)
}

#[tauri::command]
pub async fn add_to_playlist(
    state: State<'_, AppState>,
    id: i64,
    item_ids: Vec<i64>,
) -> CommandResult<usize> {
    Ok(state.db.add_to_playlist(id, &item_ids).await?)
}

/// Add files or URLs (e.g. from the queue or history).
#[tauri::command]
pub async fn add_locations_to_playlist(
    state: State<'_, AppState>,
    id: i64,
    entries: Vec<LocationEntry>,
) -> CommandResult<usize> {
    Ok(state.db.add_locations_to_playlist(id, &entries).await?)
}

#[tauri::command]
pub async fn remove_playlist_entry(
    state: State<'_, AppState>,
    id: i64,
    entry_id: i64,
) -> CommandResult<()> {
    Ok(state.db.remove_playlist_entry(id, entry_id).await?)
}

#[tauri::command]
pub async fn move_playlist_entry(
    state: State<'_, AppState>,
    id: i64,
    entry_id: i64,
    to: usize,
) -> CommandResult<()> {
    Ok(state.db.move_playlist_entry(id, entry_id, to).await?)
}

/// Queue entries for a playlist: library items with their best file,
/// files and URLs as they are. Items with no playable file are skipped.
async fn queue_entries(state: &AppState, id: i64) -> CommandResult<Vec<QueueEntry>> {
    let mut out = Vec::new();
    for e in state.db.playlist_entries(id).await? {
        match (&e.item, &e.location) {
            (Some(item), _) => {
                let (rows, _) = state.db.queue_for_item(item.id).await?;
                if let Some(row) = rows.into_iter().find(|r| r.item_id == item.id) {
                    out.push(super::queue::entry(row));
                }
            }
            (None, Some(location)) => {
                let mut q = QueueEntry::for_location(location);
                q.title = e.title.clone();
                out.push(q);
            }
            (None, None) => {}
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn play_playlist(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    id: i64,
    start: Option<usize>,
) -> CommandResult<OpenResult> {
    let entries = queue_entries(&state, id).await?;
    if entries.is_empty() {
        return Err(CommandError::Invalid(
            "the playlist has nothing that can be played".into(),
        ));
    }
    playback
        .play_queue(&app, entries, start.unwrap_or(0), true)
        .await
}

/// Write the playlist as an extended M3U file.
#[tauri::command]
pub async fn export_playlist(
    state: State<'_, AppState>,
    id: i64,
    path: String,
) -> CommandResult<usize> {
    let entries: Vec<M3uEntry> = queue_entries(&state, id)
        .await?
        .into_iter()
        .map(|e| M3uEntry {
            title: Some(match &e.subtitle {
                Some(sub) if e.kind.as_deref() == Some("track") => format!("{sub} - {}", e.title),
                _ => e.title,
            }),
            duration_secs: e.duration_ms.map(|ms| ms / 1000),
            location: e.location,
        })
        .collect();
    let n = entries.len();
    tokio::fs::write(&path, m3u::write(&entries))
        .await
        .map_err(|e| CommandError::Invalid(format!("cannot write {path}: {e}")))?;
    Ok(n)
}

/// A new playlist and what the import left out (see `m3u::M3uParse`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistImport {
    // Flattened so callers that only read the playlist keep working.
    #[serde(flatten)]
    playlist: PlaylistSummary,
    /// Lines refused or over the entry cap.
    skipped: usize,
    /// The file was longer than the import reads, or had more entries than
    /// it keeps.
    truncated: bool,
}

/// Create a playlist from an M3U/M3U8 file. Paths in a library become
/// library entries. Returns the new playlist and what was left out.
#[tauri::command]
pub async fn import_playlist(
    state: State<'_, AppState>,
    path: String,
) -> CommandResult<PlaylistImport> {
    let file = PathBuf::from(&path);
    let read = file.clone();
    let (text, cut) = tokio::task::spawn_blocking(move || m3u::read_capped(&read))
        .await
        .map_err(|e| CommandError::Invalid(format!("cannot read {path}: {e}")))?
        .map_err(|e| CommandError::Invalid(format!("cannot read {path}: {e}")))?;
    let base = file.parent().map(PathBuf::from).unwrap_or_default();
    let on_shares = state.db.remote_locations().await?;
    let parsed = m3u::parse_with(&text, &base, &|l| on_shares.contains(l));
    let entries: Vec<LocationEntry> = parsed
        .entries
        .into_iter()
        .map(|e| LocationEntry {
            location: e.location,
            title: e.title,
        })
        .collect();
    if entries.is_empty() {
        return Err(CommandError::Invalid(format!(
            "{path} lists no usable entries"
        )));
    }
    let name = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported playlist".into());
    let id = state.db.create_playlist(&name, None).await?;
    state.db.add_locations_to_playlist(id, &entries).await?;
    Ok(PlaylistImport {
        playlist: state.db.playlist(id).await?,
        skipped: parsed.skipped,
        truncated: parsed.truncated || cut,
    })
}
