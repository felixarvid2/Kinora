//! Kinora servers the app is signed in to: saved servers, browsing and
//! playback.

use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use kinora_db::{Download, RemoteServer};

use crate::downloads::DownloadService;
use crate::playback::{OpenResult, PlaybackService};
use crate::remote::{RemoteListing, RemoteService};
use crate::{AppState, CommandError, CommandResult};

#[tauri::command]
pub async fn remote_servers(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
) -> CommandResult<Vec<RemoteServer>> {
    remote.list(&state.db).await
}

/// Sign in to a server and save it. The password is used once and not kept.
#[tauri::command]
pub async fn add_remote_server(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    name: String,
    address: String,
    username: String,
    password: String,
) -> CommandResult<RemoteServer> {
    remote
        .add(&state.db, &name, &address, &username, &password)
        .await
}

#[tauri::command]
pub async fn sign_in_remote_server(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    password: String,
) -> CommandResult<RemoteServer> {
    remote.sign_in_again(&state.db, id, &password).await
}

/// What each device signed in to a server is playing (`null` unless this
/// account is an administrator there).
#[tauri::command]
pub async fn remote_now_playing(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
) -> CommandResult<Option<serde_json::Value>> {
    remote.now_playing(&state.db, id).await
}

/// Stream at most `max_height` lines from this server (it transcodes), or
/// the original file with `null`.
#[tauri::command]
pub async fn set_remote_stream_quality(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    max_height: Option<u32>,
) -> CommandResult<RemoteServer> {
    remote.set_stream_quality(&state.db, id, max_height).await
}

/// Sign out, delete the token, cached images and downloaded copies.
#[tauri::command]
pub async fn remove_remote_server(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    downloads: State<'_, DownloadService>,
    id: i64,
) -> CommandResult<()> {
    downloads.remove_server(&state.db, &state.paths, id).await?;
    remote.remove(&state.db, &state.paths, id).await
}

#[tauri::command]
pub async fn remote_libraries(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
) -> CommandResult<Value> {
    remote.libraries(&state.db, id).await
}

#[tauri::command]
pub async fn remote_resume_row(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    next: bool,
) -> CommandResult<Vec<Value>> {
    remote.resume_row(&state.db, &state.paths, id, next).await
}

/// Items on a server; `query` is the server's item query (library,
/// parent, kinds, sort, search, limit, offset).
#[tauri::command]
pub async fn remote_items(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    query: Value,
) -> CommandResult<RemoteListing> {
    remote.items(&state.db, &state.paths, id, query).await
}

#[tauri::command]
pub async fn remote_item(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    item: i64,
) -> CommandResult<Value> {
    remote.item(&state.db, &state.paths, id, item).await
}

/// Play items of a server in order, starting at `start`.
#[tauri::command]
pub async fn play_remote(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    id: i64,
    items: Vec<i64>,
    start: Option<usize>,
    titles: Option<Vec<String>>,
    start_paused: Option<bool>,
) -> CommandResult<OpenResult> {
    if start_paused == Some(true)
        && let [item] = items.as_slice()
    {
        let server = app.state::<AppState>().db.get_remote_server(id).await?;
        let location = format!("{}/api/items/{item}/stream", server.url);
        let mut entry = kinora_playback::QueueEntry::for_location(&location);
        if let Some(title) = titles.and_then(|v| v.into_iter().next()) {
            entry.title = title.chars().take(500).collect();
            entry.named = true;
        }
        return playback
            .play_queue_with_pause(&app, vec![entry], 0, false, true)
            .await;
    }
    if items.len() > 500 {
        return Err(CommandError::Invalid(
            "at most 500 items can be queued".into(),
        ));
    }
    let locations = {
        let state = app.state::<AppState>();
        app.state::<RemoteService>()
            .locations(&state.db, id, &items)
            .await?
    };
    super::queue::play_locations(app, playback, locations, start, titles).await
}

#[tauri::command]
pub async fn downloads(state: State<'_, AppState>) -> CommandResult<Vec<Download>> {
    Ok(state.db.list_downloads().await?)
}

/// Download an item of a server for offline viewing: the original file,
/// or a copy the server transcodes down to `max_height`.
#[tauri::command]
pub async fn download_item(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    downloads: State<'_, DownloadService>,
    id: i64,
    item: i64,
    max_height: Option<u32>,
) -> CommandResult<Download> {
    downloads
        .add(&state.db, &state.paths, &remote, id, item, max_height)
        .await
}

#[tauri::command]
pub async fn download_stream(
    state: State<'_, AppState>,
    downloads: State<'_, DownloadService>,
    stream: kinora_db::SavedStream,
    travel: Option<bool>,
    url: String,
) -> CommandResult<Download> {
    let valid = url.starts_with("https://")
        || (stream.kind == "torrent"
            && (url.starts_with("magnet:?")
                || url.starts_with("http://127.0.0.1:")
                || url.starts_with("http://localhost:")));
    if !valid || stream.source.as_ref().is_some_and(|link| link != &url) {
        return Err(CommandError::Invalid("invalid download source".into()));
    }
    if stream.kind != "torrent"
        && let Some(episode) = kinora_torrent::Episode::from_location(&stream.location)
        && (episode.matches_filename(&stream.filename) == Some(false)
            || episode.matches_url(&url) == Some(false))
    {
        return Err(CommandError::Invalid("wrong_episode".into()));
    }
    let automatic = travel.unwrap_or_default();
    if automatic {
        let durable = url.starts_with("https://") && !url.contains(['?', '#', '@'])
            || stream.kind == "torrent"
                && url.starts_with("magnet:?xt=urn:btih:")
                && !url.contains('&');
        if !durable || stream.source.as_ref() != Some(&url) {
            return Err(CommandError::Invalid("temporary travel source".into()));
        }
    }
    let d = state.db.queue_stream_copy(&stream, automatic).await?;
    downloads
        .resume_stream(&state.db, &state.paths, d, Some(url))
        .await
}

#[tauri::command]
pub async fn pause_download(
    state: State<'_, AppState>,
    downloads: State<'_, DownloadService>,
    id: i64,
) -> CommandResult<Download> {
    downloads.pause(&state.db, &state.paths, id).await
}

#[tauri::command]
pub async fn resume_download(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    downloads: State<'_, DownloadService>,
    id: i64,
) -> CommandResult<Download> {
    let d = state.db.get_download(id).await?;
    if d.stream_location.is_some() {
        return downloads
            .resume_stream(&state.db, &state.paths, d, None)
            .await;
    }
    downloads.resume(&state.db, &state.paths, &remote, id).await
}

#[tauri::command]
pub async fn remove_download(
    state: State<'_, AppState>,
    downloads: State<'_, DownloadService>,
    id: i64,
) -> CommandResult<()> {
    downloads.remove(&state.db, &state.paths, id).await
}

/// Play a finished download (resuming where the server says, when it
/// answers).
#[tauri::command]
pub async fn play_download(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    id: i64,
    start_paused: Option<bool>,
) -> CommandResult<OpenResult> {
    let (location, title) = {
        let state = app.state::<AppState>();
        app.state::<DownloadService>()
            .playable(&state.db, &state.paths, &app.state::<RemoteService>(), id)
            .await?
    };
    if let Some(key) = app
        .state::<AppState>()
        .db
        .get_download(id)
        .await?
        .stream_location
    {
        let mut entry = kinora_playback::QueueEntry::for_location(&key);
        entry.title = title;
        entry.named = true;
        // Keep the last online source if the viewer later deletes the copy.
        let replay = app
            .state::<AppState>()
            .db
            .stream_replay(&key)
            .await
            .ok()
            .flatten();
        let source = crate::playback::StreamSource::Direct(location, replay);
        return playback
            .play_stream(&app, entry, source, start_paused.unwrap_or_default())
            .await;
    }
    super::queue::play_locations(app, playback, vec![location], Some(0), Some(vec![title])).await
}

#[tauri::command]
pub async fn paired_login(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    address: String,
    name: String,
    code: String,
) -> CommandResult<RemoteServer> {
    remote.pair(&state.db, &name, &address, &code).await
}

#[tauri::command]
pub async fn tv_remote(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    session: Option<String>,
    command: Option<Value>,
) -> CommandResult<Value> {
    remote
        .tv_remote(&state.db, id, session.as_deref(), command.as_ref())
        .await
}

#[tauri::command]
pub async fn screen_exchange(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    created_at: i64,
    request: kinora_db::handoff::Action,
) -> CommandResult<Value> {
    remote
        .screen_exchange(&state.db, id, created_at, request)
        .await
}

#[tauri::command]
pub fn screen_stage(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    location: String,
    action: String,
    transfer: String,
    seconds: Option<f64>,
) -> CommandResult<u16> {
    playback.screen_stage(&app, location, &action, transfer, seconds)
}

#[tauri::command]
pub async fn device_action(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    id: i64,
    action: String,
    device: Option<i64>,
    decision: Option<kinora_db::CatalogueDecision>,
) -> CommandResult<Value> {
    remote
        .device_action(&state.db, id, &action, device, decision.as_ref())
        .await
}

/// Retry even an already paused server item after the network comes back.
/// Never accept an item, URL or position from the webview for the report.
#[tauri::command]
pub async fn send_server_position(
    state: State<'_, AppState>,
    remote: State<'_, RemoteService>,
    playback: State<'_, PlaybackService>,
    location: String,
) -> CommandResult<bool> {
    let Some(snapshot) = playback.snapshot().filter(|s| {
        s.paused
            && s.position > 0.
            && s.location.as_ref() == Some(&location)
            && location.starts_with("http")
            && location.ends_with("/stream")
            && location.contains("/api/items/")
    }) else {
        return Ok(false);
    };
    Ok(remote
        .report(
            &state.db,
            &state.paths,
            &location,
            snapshot.position,
            snapshot.duration,
            false,
        )
        .await)
}
