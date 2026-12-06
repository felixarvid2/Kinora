use kinora_db::NetworkSource;
use tauri::State;

use crate::dlna::{MediaServerListing, MediaServers};
use crate::network::{NetworkListing, NetworkService};
use crate::{AppState, CommandResult};
use kinora_network::DlnaServer;

#[tauri::command]
pub async fn network_sources(state: State<'_, AppState>) -> CommandResult<Vec<NetworkSource>> {
    Ok(state.db.list_network_sources().await?)
}

/// Try an address and credentials without saving them.
#[tauri::command]
pub async fn test_network_source(
    network: State<'_, NetworkService>,
    uri: String,
    username: Option<String>,
    password: Option<String>,
) -> CommandResult<usize> {
    network
        .test(&uri, username.as_deref(), password.as_deref())
        .await
}

/// Save a location after checking that it can be reached. The password
/// goes to the system keychain.
#[tauri::command]
pub async fn add_network_source(
    state: State<'_, AppState>,
    network: State<'_, NetworkService>,
    name: String,
    uri: String,
    username: Option<String>,
    password: Option<String>,
) -> CommandResult<NetworkSource> {
    network
        .add(
            &state.db,
            &name,
            &uri,
            username.as_deref(),
            password.as_deref(),
        )
        .await
}

#[tauri::command]
pub async fn rename_network_source(
    state: State<'_, AppState>,
    id: i64,
    name: String,
) -> CommandResult<()> {
    Ok(state.db.rename_network_source(id, &name).await?)
}

#[tauri::command]
pub async fn remove_network_source(
    state: State<'_, AppState>,
    network: State<'_, NetworkService>,
    id: i64,
) -> CommandResult<()> {
    network.remove(&state.db, id).await
}

#[tauri::command]
pub async fn browse_network(
    state: State<'_, AppState>,
    network: State<'_, NetworkService>,
    id: i64,
    path: Option<String>,
) -> CommandResult<NetworkListing> {
    network
        .browse(&state.db, id, path.as_deref().unwrap_or(""))
        .await
}

/// DLNA/UPnP media servers on the local network. Searches (for a few
/// seconds) the first time and when `refresh` is set.
#[tauri::command]
pub async fn media_servers(
    servers: State<'_, MediaServers>,
    refresh: Option<bool>,
) -> CommandResult<Vec<DlnaServer>> {
    servers.list(refresh.unwrap_or(false)).await
}

/// The contents of a folder (`id`, `"0"` at the top) on a media server.
#[tauri::command]
pub async fn browse_media_server(
    servers: State<'_, MediaServers>,
    location: String,
    id: Option<String>,
) -> CommandResult<MediaServerListing> {
    servers
        .browse(&location, id.as_deref().unwrap_or("0"))
        .await
}
