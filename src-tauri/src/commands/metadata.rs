use kinora_db::ItemDetail;
use kinora_metadata::{Candidate, LookupKind, MatchOutcome};
use tauri::{AppHandle, Emitter, State};

use crate::library::CHANGED_EVENT;
use crate::metadata::{MetadataService, to_command_error};
use crate::{AppState, CommandError, CommandResult};

/// Match a library's pending items now. `retry` also retries items that
/// found no match before. Fails when online lookups are off.
#[tauri::command]
pub async fn match_library(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    id: i64,
    retry: bool,
) -> CommandResult<bool> {
    metadata.matcher(&state).await?;
    Ok(metadata.start(&app, id, retry))
}

#[tauri::command]
pub fn cancel_matching(metadata: State<'_, MetadataService>, id: i64) -> bool {
    metadata.cancel(id)
}

#[tauri::command]
pub fn running_matches(metadata: State<'_, MetadataService>) -> Vec<i64> {
    metadata.running()
}

/// Search the provider for an item (fix match). `query` and `year` default
/// to the item's own title and year; albums are narrowed by their artist.
#[tauri::command]
pub async fn search_metadata(
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
    query: Option<String>,
    year: Option<i64>,
) -> CommandResult<Vec<Candidate>> {
    let matcher = metadata.matcher(&state).await?;
    let t = state.db.match_target(item_id).await?;
    let kind = LookupKind::from_item_kind(&t.kind)
        .ok_or_else(|| CommandError::Invalid(format!("{} items cannot be matched", t.kind)))?;
    let query = query
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty())
        .unwrap_or(t.title);
    let artist = (kind == LookupKind::Album)
        .then_some(t.parent_title.as_deref())
        .flatten();
    matcher
        .search(kind, &query, year.or(t.year), artist)
        .await
        .map_err(to_command_error)
}

/// Apply a candidate the user chose.
#[tauri::command]
pub async fn apply_match(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
    provider: String,
    provider_id: String,
) -> CommandResult<ItemDetail> {
    let matcher = metadata.matcher(&state).await?;
    matcher
        .apply_candidate(item_id, &provider, &provider_id)
        .await
        .map_err(to_command_error)?;
    let detail = state.db.item_detail(item_id).await?;
    let _ = app.emit(CHANGED_EVENT, detail.summary.library_id);
    Ok(detail)
}

/// Fetch an item's metadata again (or match it, if it has none).
#[tauri::command]
pub async fn refresh_item_metadata(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
) -> CommandResult<MatchOutcome> {
    let matcher = metadata.matcher(&state).await?;
    let outcome = matcher
        .refresh_item(item_id)
        .await
        .map_err(to_command_error)?;
    let library_id = state.db.item_detail(item_id).await?.summary.library_id;
    let _ = app.emit(CHANGED_EVENT, library_id);
    Ok(outcome)
}
