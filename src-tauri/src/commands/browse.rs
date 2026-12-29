use kinora_db::{
    ItemDetail, ItemEdit, ItemQuery, ItemSort, ItemSummary, SavedStream, SearchQuery,
    SearchResults, StreamProgress, StreamTitle,
};
use tauri::{AppHandle, Emitter, State};

use crate::library::LibraryService;
use crate::{AppState, CommandResult};

#[tauri::command]
pub async fn next_for_show(
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<Option<ItemSummary>> {
    Ok(state.db.next_for_show(id).await?)
}

#[tauri::command]
pub async fn profile_entries(
    state: State<'_, AppState>,
) -> CommandResult<Vec<kinora_db::ProfileEntry>> {
    Ok(state.db.profile_entries().await?)
}

#[tauri::command]
pub async fn save_profile_values(
    state: State<'_, AppState>,
    values: Vec<kinora_db::ProfileValue>,
) -> CommandResult<()> {
    Ok(state.db.save_profile_values(&values).await?)
}

#[tauri::command]
pub async fn catalogue_versions(
    state: State<'_, AppState>,
    location: String,
) -> CommandResult<Vec<kinora_db::CatalogueVersion>> {
    Ok(state.db.catalogue_versions(&location).await?)
}

#[tauri::command]
pub async fn stream_activity(
    state: State<'_, AppState>,
) -> CommandResult<kinora_db::StreamActivity> {
    Ok(state.db.stream_activity().await?)
}

#[tauri::command]
pub async fn remember_stream_catalogue(
    state: State<'_, AppState>,
    entry: kinora_db::StreamCatalogueEntry,
) -> CommandResult<()> {
    Ok(state.db.remember_stream_catalogue(&entry).await?)
}

#[tauri::command]
pub async fn stream_titles(
    state: State<'_, AppState>,
    location: Option<String>,
) -> CommandResult<Vec<StreamTitle>> {
    Ok(state.db.stream_titles(location.as_deref()).await?)
}

#[tauri::command]
pub async fn set_stream_title(
    state: State<'_, AppState>,
    item: StreamTitle,
    saved: bool,
) -> CommandResult<()> {
    Ok(state.db.set_stream_title(&item, saved).await?)
}

#[tauri::command]
pub async fn set_stream_watched(
    app: AppHandle,
    state: State<'_, AppState>,
    location: String,
    episodes: Vec<(u32, u32)>,
    watched: bool,
) -> CommandResult<()> {
    state
        .db
        .set_stream_watched(&location, &episodes, watched)
        .await?;
    let _ = app.emit("player://stream-progress", location);
    Ok(())
}

#[tauri::command]
pub async fn stream_progress(
    state: State<'_, AppState>,
    location: String,
) -> CommandResult<Vec<StreamProgress>> {
    Ok(state.db.stream_progress(&location).await?)
}

#[tauri::command]
pub async fn saved_streams(
    state: State<'_, AppState>,
    location: Option<String>,
) -> CommandResult<Vec<SavedStream>> {
    Ok(state.db.saved_streams(location.as_deref()).await?)
}

#[tauri::command]
pub async fn save_stream(state: State<'_, AppState>, stream: SavedStream) -> CommandResult<()> {
    Ok(state.db.save_stream(&stream).await?)
}

#[tauri::command]
pub async fn remove_saved_stream(
    state: State<'_, AppState>,
    location: String,
) -> CommandResult<()> {
    Ok(state.db.remove_saved_stream(&location).await?)
}

#[tauri::command]
pub async fn list_items(
    state: State<'_, AppState>,
    query: ItemQuery,
) -> CommandResult<Vec<ItemSummary>> {
    Ok(state.db.list_items(&query).await?)
}

/// How many items `list_items` would list without its limit, offset or
/// `after_id` (the count of the whole grid, not of the page after a key).
#[tauri::command]
pub async fn count_items(state: State<'_, AppState>, query: ItemQuery) -> CommandResult<i64> {
    Ok(state.db.count_items(&query).await?)
}

/// Search every library: titles, original titles and descriptions. The list
/// only (the search page pages with `search_page`).
#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    text: String,
    per_kind: Option<i64>,
) -> CommandResult<Vec<ItemSummary>> {
    let query = SearchQuery {
        text,
        limit: per_kind,
        ..Default::default()
    };
    Ok(state.db.search(&query).await?.items)
}

/// A page of a search per kind, with how many items of each kind match in
/// all. `offset` is how many of each kind's matches the page before held.
#[tauri::command]
pub async fn search_page(
    state: State<'_, AppState>,
    query: SearchQuery,
) -> CommandResult<SearchResults> {
    Ok(state.db.search(&query).await?)
}

/// A person and everything in the library they are credited on.
#[tauri::command]
pub async fn person(state: State<'_, AppState>, id: i64) -> CommandResult<kinora_db::PersonDetail> {
    Ok(state.db.person(id).await?)
}

#[tauri::command]
pub async fn item_detail(state: State<'_, AppState>, id: i64) -> CommandResult<ItemDetail> {
    Ok(state.db.item_detail(id).await?)
}

/// Rows for the home screen.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeRows {
    continue_watching: Vec<ItemSummary>,
    next_up: Vec<ItemSummary>,
    recently_added_movies: Vec<ItemSummary>,
    recently_added_shows: Vec<ItemSummary>,
    recently_added: Vec<ItemSummary>,
    recently_watched: Vec<ItemSummary>,
    favorites: Vec<ItemSummary>,
}

#[tauri::command]
pub async fn home_rows(state: State<'_, AppState>) -> CommandResult<HomeRows> {
    let db = &state.db;
    let recent = |kinds: &[&str], sort: ItemSort| ItemQuery {
        kinds: kinds.iter().map(|k| k.to_string()).collect(),
        sort,
        descending: true,
        limit: Some(20),
        ..Default::default()
    };
    let mut watched = recent(
        &["movie", "episode", "video", "track"],
        ItemSort::LastPlayed,
    );
    watched.limit = Some(60);
    let recently_watched = db
        .list_items(&watched)
        .await?
        .into_iter()
        .filter(|i| i.play_count > 0)
        .take(20)
        .collect();
    let mut favs = recent(
        &["movie", "show", "album", "artist", "video"],
        ItemSort::Title,
    );
    favs.favorites_only = true;
    favs.descending = false;
    Ok(HomeRows {
        continue_watching: db.items_in_progress(20).await?,
        next_up: db.next_up(20).await?,
        recently_added_movies: db.list_items(&recent(&["movie"], ItemSort::Added)).await?,
        recently_added_shows: db.list_items(&recent(&["show"], ItemSort::Added)).await?,
        recently_added: db
            .list_items(&recent(
                &["movie", "episode", "album", "video"],
                ItemSort::Added,
            ))
            .await?,
        recently_watched,
        favorites: db.list_items(&favs).await?,
    })
}

#[tauri::command]
pub async fn set_watched(state: State<'_, AppState>, id: i64, watched: bool) -> CommandResult<()> {
    Ok(state.db.set_watched(id, watched).await?)
}

#[tauri::command]
pub async fn set_favorite(
    state: State<'_, AppState>,
    id: i64,
    favorite: bool,
) -> CommandResult<()> {
    Ok(state.db.set_favorite(id, favorite).await?)
}

/// Make a file the version that plays for an item (`None`: the best one).
#[tauri::command]
pub async fn set_preferred_file(
    state: State<'_, AppState>,
    id: i64,
    file_id: Option<i64>,
) -> CommandResult<()> {
    Ok(state.db.set_preferred_file(id, file_id).await?)
}

#[tauri::command]
pub async fn edit_item(
    state: State<'_, AppState>,
    id: i64,
    edit: ItemEdit,
) -> CommandResult<ItemDetail> {
    state.db.edit_item(id, &edit).await?;
    Ok(state.db.item_detail(id).await?)
}

#[tauri::command]
pub async fn genres(
    state: State<'_, AppState>,
    library_id: Option<i64>,
) -> CommandResult<Vec<String>> {
    Ok(state.db.genres(library_id).await?)
}

#[tauri::command]
pub fn scan_library(app: AppHandle, library: State<'_, LibraryService>, id: i64) -> bool {
    library.start_scan(&app, id)
}

#[tauri::command]
pub fn cancel_scan(library: State<'_, LibraryService>, id: i64) -> bool {
    library.cancel_scan(id)
}

#[tauri::command]
pub fn running_scans(library: State<'_, LibraryService>) -> Vec<i64> {
    library.running_scans()
}

async fn changed_item(app: &AppHandle, state: &AppState, id: i64) -> CommandResult<ItemDetail> {
    let detail = state.db.item_detail(id).await?;
    let _ = app.emit(crate::library::CHANGED_EVENT, detail.summary.library_id);
    Ok(detail)
}

/// Merge `source` into `target` (duplicates of one movie, show or album).
#[tauri::command]
pub async fn merge_items(
    app: AppHandle,
    state: State<'_, AppState>,
    target: i64,
    source: i64,
) -> CommandResult<ItemDetail> {
    state.db.merge_items(target, source).await?;
    changed_item(&app, &state, target).await
}

/// Give one version of a movie its own item. Returns the new item.
#[tauri::command]
pub async fn split_file(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    file_id: i64,
) -> CommandResult<ItemDetail> {
    let new_id = state.db.split_file(id, file_id).await?;
    changed_item(&app, &state, new_id).await
}

/// Move an episode to another show (or season, or number).
#[tauri::command]
pub async fn move_episode(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    show_id: i64,
    season: i32,
    episode: i32,
) -> CommandResult<ItemDetail> {
    let id = state.db.move_episode(id, show_id, season, episode).await?;
    changed_item(&app, &state, id).await
}
