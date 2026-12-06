//! Installing and managing plugins.

use tauri::State;

use crate::plugins::{PluginOffer, PluginService, PluginView};
use crate::{AppState, CommandResult};

/// Read a plugin folder's manifest for the install dialog (runs nothing).
#[tauri::command]
pub async fn inspect_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, PluginService>,
    path: String,
) -> CommandResult<PluginOffer> {
    plugins.inspect(&state, &path).await
}

/// Install the plugin in `path` with exactly the permissions in `granted`.
#[tauri::command]
pub async fn install_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, PluginService>,
    path: String,
    granted: Vec<String>,
) -> CommandResult<PluginView> {
    plugins.install(&state, &path, granted).await
}

#[tauri::command]
pub async fn list_plugins(
    state: State<'_, AppState>,
    plugins: State<'_, PluginService>,
) -> CommandResult<Vec<PluginView>> {
    plugins.list(&state).await
}

#[tauri::command]
pub async fn set_plugin_enabled(
    state: State<'_, AppState>,
    plugins: State<'_, PluginService>,
    id: String,
    enabled: bool,
) -> CommandResult<PluginView> {
    plugins.set_enabled(&state, &id, enabled).await
}

#[tauri::command]
pub async fn remove_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, PluginService>,
    id: String,
) -> CommandResult<()> {
    plugins.remove(&state, &id).await
}
