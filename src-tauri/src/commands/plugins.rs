//! Installing and managing plugins.

use std::sync::Arc;

use tauri::State;

use crate::plugins::{PluginOffer, PluginService, PluginView};
use crate::{AppState, CommandResult};

/// Read a plugin folder's manifest for the install dialog (runs nothing).
#[tauri::command]
pub async fn inspect_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    path: String,
) -> CommandResult<PluginOffer> {
    plugins.inspect(&state, &path).await
}

/// Install the plugin in `path` with exactly the permissions in `granted`.
/// `id` is the id the install dialog showed; the plugin must still have it.
#[tauri::command]
pub async fn install_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    path: String,
    id: String,
    granted: Vec<String>,
) -> CommandResult<PluginView> {
    plugins.install(&state, &path, &id, granted).await
}

#[tauri::command]
pub async fn list_plugins(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
) -> CommandResult<Vec<PluginView>> {
    plugins.list(&state).await
}

#[tauri::command]
pub async fn set_plugin_enabled(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    id: String,
    enabled: bool,
) -> CommandResult<PluginView> {
    plugins.set_enabled(&state, &id, enabled).await
}

#[tauri::command]
pub async fn remove_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    id: String,
) -> CommandResult<()> {
    plugins.remove(&state, &id).await
}

/// What is playing, as a subtitle search: the library item's title, year,
/// season and episode when it is one, else the file name; with the
/// preferred subtitle languages from Settings.
#[tauri::command]
pub async fn subtitle_query(
    state: State<'_, AppState>,
    playback: State<'_, crate::playback::PlaybackService>,
) -> CommandResult<kinora_plugins::SubtitleQuery> {
    let current = playback
        .queue()
        .current
        .and_then(|i| playback.queue().entries.get(i).cloned())
        .ok_or_else(|| crate::CommandError::Invalid("nothing is playing".into()))?;
    let name_of = |location: &str| {
        location
            .split(['?', '#'])
            .next()
            .and_then(|l| l.rsplit(['/', '\\']).find(|p| !p.is_empty()))
            .map(|n| n.chars().take(300).collect::<String>())
    };
    let mut file_name = name_of(&current.location);
    let languages = state.settings.read().await.subtitles.languages.clone();
    let mut query = kinora_plugins::SubtitleQuery {
        title: current.title.clone(),
        languages,
        file_name: None,
        ..Default::default()
    };
    if let Some(id) = current.item_id {
        // A library file's own name says more than a stream URL's (files on
        // shares and servers play through a local proxy).
        let detail = state.db.item_detail(id).await?;
        let played = detail
            .files
            .iter()
            .find(|f| f.file.path == current.location)
            .or(detail.files.first());
        if let Some(f) = played {
            file_name = name_of(&f.file.path);
        }
        let item = state.db.item_summary(id).await?;
        let number = |n: Option<i64>| n.and_then(|n| u32::try_from(n).ok());
        if item.kind == "episode" {
            query.title = item.parent_title.clone().unwrap_or(item.title.clone());
            query.season = number(item.season_number);
            query.episode = number(item.episode_number);
        } else {
            query.title = item.title.clone();
            query.year = number(item.year);
        }
    }
    query.file_name = file_name;
    Ok(query)
}

/// Ask the running subtitle plugins for subtitles.
#[tauri::command]
pub async fn search_plugin_subtitles(
    plugins: State<'_, Arc<PluginService>>,
    query: kinora_plugins::SubtitleQuery,
) -> CommandResult<Vec<crate::plugins::PluginSubtitle>> {
    plugins.search_subtitles(&query).await
}

/// Download a subtitle a plugin offered and load it into the player.
/// Returns the saved file's path.
#[tauri::command]
pub async fn load_plugin_subtitle(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    playback: State<'_, crate::playback::PlaybackService>,
    plugin: String,
    id: String,
) -> CommandResult<String> {
    let path = plugins.fetch_subtitle(&state, &plugin, &id).await?;
    let path = path.to_string_lossy().into_owned();
    playback.with_player(|p| p.add_subtitle(&path))?;
    // Loaded again whenever this plays.
    if let Some(location) = playback.session_location() {
        state.db.remember_subtitle(&location, &path).await?;
    }
    Ok(path)
}

/// An item as item action plugins see it.
async fn action_item(state: &AppState, item_id: i64) -> CommandResult<kinora_plugins::ActionItem> {
    let detail = state.db.item_detail(item_id).await?;
    let s = &detail.summary;
    let number = |n: Option<i64>| n.and_then(|n| u32::try_from(n).ok());
    Ok(kinora_plugins::ActionItem {
        kind: s.kind.clone(),
        title: s.title.clone(),
        year: number(s.year),
        parent_title: s.parent_title.clone(),
        season: number(s.season_number),
        episode: number(s.episode_number),
        external_ids: detail
            .external_ids
            .iter()
            .map(|e| (e.provider.clone(), e.external_id.clone()))
            .collect(),
    })
}

/// The actions running item action plugins offer for an item.
#[tauri::command]
pub async fn plugin_item_actions(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    item_id: i64,
) -> CommandResult<Vec<crate::plugins::PluginAction>> {
    let item = action_item(&state, item_id).await?;
    Ok(plugins.item_actions(item_id, &item).await)
}

/// Carry out an action a plugin offered for an item: a message to show, or
/// a link the user is asked about before it opens.
#[tauri::command]
pub async fn run_plugin_item_action(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    plugin: String,
    id: String,
    item_id: i64,
) -> CommandResult<kinora_plugins::ActionOutcome> {
    let item = action_item(&state, item_id).await?;
    plugins.run_item_action(&plugin, &id, item_id, item).await
}

/// Open a link a plugin action returned, after the user agreed.
#[tauri::command]
pub async fn open_plugin_link(
    plugins: State<'_, Arc<PluginService>>,
    url: String,
) -> CommandResult<()> {
    plugins.open_link(&url)
}
