//! Only accept a key on connect. Neither credentials nor unrestricted links
//! are returned to the webview or recorded in library and history rows.
use std::time::Duration;

use kinora_network::{
    CredentialStore, KeyringStore,
    debrid::{Availability, Debrid, Info, Torrent},
};
use kinora_torrent::TorrentRequest;
use serde::Serialize;
use tauri::{AppHandle, Listener, State};

use crate::{
    AppState, CommandError, CommandResult,
    playback::{OpenResult, PlaybackService, StreamSource},
};

fn invalid(code: &str) -> CommandError {
    CommandError::Invalid(code.into())
}
fn reference(state: &AppState) -> String {
    format!("real-debrid-{}", state.db.user_id())
}
async fn stored(state: &AppState) -> CommandResult<Option<String>> {
    let name = reference(state);
    tokio::task::spawn_blocking(move || KeyringStore.get(&name))
        .await
        .map_err(|_| invalid("rd_store"))?
        .map_err(|_| invalid("rd_store"))
}
async fn client(state: &AppState) -> CommandResult<Debrid> {
    let token = stored(state).await?.ok_or_else(|| invalid("rd_auth"))?;
    Debrid::new(&token).map_err(invalid)
}

fn plus_reference(state: &AppState) -> String {
    format!("rd-plus-{}", state.db.user_id())
}

// One keychain entry represents either explicit StremThru consent or the DMM
// key. Missing entries (including upgrades) must never share the RD token.
async fn plus_setting(state: &AppState) -> CommandResult<Option<String>> {
    let name = plus_reference(state);
    tokio::task::spawn_blocking(move || KeyringStore.get(&name))
        .await
        .map_err(|_| invalid("rd_store"))?
        .map_err(|_| invalid("rd_store"))
}

#[tauri::command]
pub async fn debrid_provider(state: State<'_, AppState>) -> CommandResult<&'static str> {
    match plus_setting(&state).await?.as_deref() {
        Some("stremthru") => Ok("stremthru"),
        Some(value) if value.starts_with("dmm:") => Ok("dmm"),
        _ => Ok("off"),
    }
}

#[tauri::command]
pub async fn debrid_configure(
    state: State<'_, AppState>,
    enabled: bool,
    dmm_key: Option<String>,
) -> CommandResult<()> {
    let name = plus_reference(&state);
    let setting = if enabled {
        let token = stored(&state).await?.ok_or_else(|| invalid("rd_auth"))?;
        match dmm_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(key) => {
                if key == token || key.len() > 1024 || key.contains(char::is_whitespace) {
                    return Err(invalid("rd_plus_auth"));
                }
                // Validate before replacing an existing configuration.
                Availability::Dmm(key)
                    .check(vec!["0".repeat(40)])
                    .await
                    .map_err(invalid)?;
                Some(format!("dmm:{key}"))
            }
            None => Some("stremthru".to_owned()),
        }
    } else {
        None
    };
    tokio::task::spawn_blocking(move || match setting {
        Some(value) => KeyringStore.set(&name, &value),
        None => KeyringStore.delete(&name),
    })
    .await
    .map_err(|_| invalid("rd_store"))?
    .map_err(|_| invalid("rd_store"))
}

#[tauri::command]
pub async fn debrid_cached(
    state: State<'_, AppState>,
    provider: String,
    hashes: Vec<String>,
) -> CommandResult<Vec<String>> {
    let setting = plus_setting(&state).await?;
    let token = stored(&state).await?.ok_or_else(|| invalid("rd_auth"))?;
    let lookup = match (provider.as_str(), setting.as_deref()) {
        ("dmm", Some(value)) => Availability::Dmm(
            value
                .strip_prefix("dmm:")
                .ok_or_else(|| invalid("rd_plus_auth"))?,
        ),
        ("stremthru", Some("stremthru")) => Availability::StremThru(&token),
        _ => return Err(invalid("rd_plus_auth")),
    };
    lookup.check(hashes).await.map_err(invalid)
}

#[tauri::command]
pub fn debrid_token_page() -> CommandResult<()> {
    crate::device::open_in_browser("https://real-debrid.com/apitoken")
        .map_err(|_| invalid("rd_browser"))
}

#[tauri::command]
pub async fn debrid_connected(state: State<'_, AppState>) -> CommandResult<bool> {
    Ok(stored(&state).await?.is_some())
}

#[tauri::command]
pub async fn debrid_connect(state: State<'_, AppState>, token: String) -> CommandResult<()> {
    Debrid::new(&token)
        .map_err(invalid)?
        .verify()
        .await
        .map_err(invalid)?;
    let name = reference(&state);
    tokio::task::spawn_blocking(move || KeyringStore.set(&name, token.trim()))
        .await
        .map_err(|_| invalid("rd_store"))?
        .map_err(|_| invalid("rd_store"))
}

#[tauri::command]
pub async fn debrid_disconnect(state: State<'_, AppState>) -> CommandResult<()> {
    let name = reference(&state);
    let plus = plus_reference(&state);
    tokio::task::spawn_blocking(move || {
        KeyringStore.delete(&plus)?;
        KeyringStore.delete(&name)
    })
    .await
    .map_err(|_| invalid("rd_store"))?
    .map_err(|_| invalid("rd_store"))
}

#[tauri::command]
pub async fn debrid_torrents(state: State<'_, AppState>, page: u32) -> CommandResult<Vec<Torrent>> {
    client(&state).await?.torrents(page).await.map_err(invalid)
}

#[tauri::command]
pub async fn debrid_info(state: State<'_, AppState>, id: String) -> CommandResult<Info> {
    client(&state).await?.info(&id).await.map_err(invalid)
}

#[tauri::command]
pub async fn debrid_select(
    state: State<'_, AppState>,
    id: String,
    file_id: usize,
) -> CommandResult<()> {
    client(&state)
        .await?
        .select(&id, file_id)
        .await
        .map_err(invalid)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    id: String,
    file_id: usize,
    filename: String,
    size: u64,
}

/// A cached magnet may be ready right away. For a longer transfer leave it
/// in the user's cloud, where they can follow progress and play it later.
#[tauri::command]
pub async fn debrid_prepare(
    state: State<'_, AppState>,
    request: TorrentRequest,
) -> CommandResult<Prepared> {
    let api = client(&state).await?;
    let id = api.add(&request.source).await.map_err(invalid)?;
    let mut selected = None;
    for attempt in 0..10 {
        if attempt != 0 {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let info = api.info(&id).await.map_err(invalid)?;
        match info.status.as_str() {
            "waiting_files_selection" | "downloaded" => {
                let ready = info.status == "downloaded";
                let files = info
                    .files
                    .iter()
                    .filter(|f| !ready || f.selected == 1)
                    .map(|f| (f.id, f.path.clone(), f.bytes))
                    .collect::<Vec<_>>();
                let (file_id, filename, size) = kinora_torrent::pick_file(&files, &request)
                    .ok_or_else(|| invalid("rd_file"))?;
                if ready {
                    if selected.is_some_and(|s| s != file_id) {
                        return Err(invalid("rd_file"));
                    }
                    return Ok(Prepared {
                        id,
                        file_id,
                        filename,
                        size,
                    });
                }
                if selected.is_none() {
                    api.select(&id, file_id).await.map_err(invalid)?;
                    selected = Some(file_id);
                }
            }
            "error" | "dead" | "virus" | "magnet_error" => return Err(invalid("rd_file")),
            _ => {}
        }
    }
    Err(invalid("rd_pending"))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRequest {
    request_id: u32,
    filename: Option<String>,
    id: String,
    file_id: usize,
    location: String,
    title: String,
    previous: Option<String>,
}

#[tauri::command]
pub async fn debrid_play(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    state: State<'_, AppState>,
    request: PlayRequest,
) -> CommandResult<OpenResult> {
    // Resolving and checking the media link can take time. Back must be able to
    // cancel them before a late result replaces the current queue.
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let event = format!("debrid-cancel-{}", request.request_id);
    let listener = app.once(event, move |_| {
        let _ = cancel.send(());
    });
    let resolve = async {
        client(&state)
            .await?
            .stream(&request.id, request.file_id)
            .await
            .map_err(invalid)
    };
    let result = tokio::select! {
        biased;
        _ = cancelled => Err(invalid("rd_cancelled")),
        stream = resolve => stream,
    };
    app.unlisten(listener);
    let stream = result?;
    super::queue::play_catalogue(
        &app,
        &playback,
        &state,
        request.location,
        StreamSource::Debrid(
            stream.into(),
            kinora_db::StreamReplay::Debrid {
                id: request.id,
                file_id: request.file_id,
                filename: request.filename.unwrap_or_default(),
            },
        ),
        request.title,
        request.previous,
    )
    .await
}
