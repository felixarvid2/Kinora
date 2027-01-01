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
    crate::profiles::credential(
        state.paths.root(),
        format!("real-debrid-{}", state.db.user_id()),
    )
}
pub(super) async fn stored(state: &AppState) -> CommandResult<Option<String>> {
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
    crate::profiles::credential(
        state.paths.root(),
        format!("rd-plus-{}", state.db.user_id()),
    )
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
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
    hashes: Vec<String>,
    request_id: u32,
) -> CommandResult<Vec<String>> {
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(format!("debrid-cancel-{request_id}"), move |_| {
        let _ = cancel.send(());
    });
    let result = tokio::select! {
        biased;
        _ = cancelled => Err(invalid("rd_cancelled")),
        result = cached(&state, &provider, hashes) => result,
    };
    app.unlisten(listener);
    result
}

async fn cached(
    state: &AppState,
    provider: &str,
    hashes: Vec<String>,
) -> CommandResult<Vec<String>> {
    let (setting, token) = tokio::try_join!(plus_setting(state), stored(state))?;
    let token = token.ok_or_else(|| invalid("rd_auth"))?;
    let lookup = match (provider, setting.as_deref()) {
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
pub async fn debrid_connect(
    service: State<'_, super::stremio::Stremio>,
    state: State<'_, AppState>,
    token: String,
) -> CommandResult<()> {
    Debrid::new(&token)
        .map_err(invalid)?
        .verify()
        .await
        .map_err(invalid)?;
    service.next.clear();
    let name = reference(&state);
    tokio::task::spawn_blocking(move || KeyringStore.set(&name, token.trim()))
        .await
        .map_err(|_| invalid("rd_store"))?
        .map_err(|_| invalid("rd_store"))
}

#[tauri::command]
pub async fn debrid_disconnect(
    state: State<'_, AppState>,
    service: State<'_, super::stremio::Stremio>,
) -> CommandResult<()> {
    service.next.clear();
    service.remove(&state, None).await?;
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

// Keep transfer details inside one cancellable play operation. The response
// contains private host links and must never cross the webview boundary.
struct Prepared {
    id: String,
    file_id: usize,
    info: Info,
}

// Match against the entire pack before checking which files were selected.
// Otherwise a single previously selected episode can look like a standalone film.
fn picked(info: &Info, request: &TorrentRequest) -> Option<(usize, String, u64)> {
    // RD file IDs are one-based, whereas Stremio fileIdx starts at zero.
    let indexed = kinora_torrent::selected_index(&request.source).is_some();
    let files = info
        .files
        .iter()
        .filter_map(|f| {
            Some((
                if indexed { f.id.checked_sub(1)? } else { f.id },
                f.path.clone(),
                f.bytes,
            ))
        })
        .collect::<Vec<_>>();
    let (id, name, size) = kinora_torrent::pick_file(&files, request)?;
    Some((id + usize::from(indexed), name, size))
}

async fn existing(api: &Debrid, request: &TorrentRequest) -> CommandResult<Option<Prepared>> {
    let Some(hash) = kinora_torrent::magnet_hash(&request.source) else {
        return Ok(None);
    };
    let ready = api
        .ready_transfer(&hash, |info| picked(info, request).map(|item| item.0))
        .await
        .map_err(invalid)?;
    Ok(ready.map(|(id, file_id, info)| Prepared { id, file_id, info }))
}

/// A cached magnet may be ready right away. For a longer transfer leave it
/// in the user's cloud, where they can follow progress and play it later.
async fn prepare(api: &Debrid, request: &TorrentRequest) -> CommandResult<Prepared> {
    // Only a completed lookup may justify creating a new transfer.
    // In particular, never turn rate limiting or cancellation into a POST.
    if let Some(ready) = tokio::time::timeout(Duration::from_secs(5), existing(api, request))
        .await
        .map_err(|_| invalid("rd_network"))??
    {
        return Ok(ready);
    }
    let id = api.add(&request.source).await.map_err(invalid)?;
    let mut selected = None;
    let mut just_selected = false;
    for attempt in 0..10 {
        // Cached transfers can become playable immediately after selection.
        // Skip exactly one sleep, retaining the retry and rate limits.
        if attempt != 0 && !just_selected {
            let delay = match attempt {
                1 => 400,
                2 => 900,
                _ => 2000,
            };
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        just_selected = false;
        let info = api.info(&id).await.map_err(invalid)?;
        match info.status.as_str() {
            "waiting_files_selection" | "downloaded" => {
                let ready = info.status == "downloaded";
                let (file_id, _, _) = picked(&info, request).ok_or_else(|| invalid("rd_file"))?;
                if ready {
                    if selected.is_some_and(|s| s != file_id) || !info.can_play(file_id) {
                        return Err(invalid("rd_file"));
                    }
                    return Ok(Prepared { id, file_id, info });
                }
                if selected.is_none() {
                    api.select(&id, file_id).await.map_err(invalid)?;
                    selected = Some(file_id);
                    just_selected = true;
                }
            }
            "error" | "dead" | "virus" | "magnet_error" => return Err(invalid("rd_file")),
            _ => {}
        }
    }
    Err(invalid("rd_pending"))
}

#[derive(serde::Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub(super) enum Target {
    File { id: String, file_id: usize },
    Magnet { torrent: TorrentRequest },
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRequest {
    request_id: u32,
    #[serde(default)]
    existing_only: bool,
    #[serde(flatten)]
    target: Target,
    location: String,
    title: String,
    previous: Option<String>,
    #[serde(default)]
    start_paused: bool,
}

#[derive(Serialize)]
pub struct Played {
    #[serde(flatten)]
    result: OpenResult,
    filename: String,
    size: u64,
}

pub(super) async fn resolve(
    state: &AppState,
    location: &str,
    target: Target,
    existing_only: bool,
) -> CommandResult<super::preload::Media> {
    let api = client(state).await?;
    let prepared = match target {
        Target::File { id, file_id } => {
            let info = api.info(&id).await.map_err(invalid)?;
            Prepared { id, file_id, info }
        }
        // A reported hit is a hint, not permission to start a cloud
        // transfer. Automatic selection may only reuse a ready file.
        Target::Magnet { torrent } if existing_only => {
            tokio::time::timeout(Duration::from_secs(5), existing(&api, &torrent))
                .await
                .map_err(|_| invalid("rd_network"))??
                .ok_or_else(|| invalid("rd_file"))?
        }
        Target::Magnet { torrent } => prepare(&api, &torrent).await?,
    };
    // A saved cloud file ID may now resolve to a different episode.
    // Check the fresh listing before requesting an unrestricted URL.
    if let Some(episode) = kinora_torrent::Episode::from_location(location)
        && let Some(file) = prepared
            .info
            .files
            .iter()
            .find(|f| f.id == prepared.file_id)
        && episode.matches_filename(&file.path) == Some(false)
    {
        return Err(invalid("rd_episode"));
    }
    let stream = api
        .stream_file(&prepared.info, prepared.file_id)
        .await
        .map_err(invalid)?;
    let file = prepared
        .info
        .files
        .into_iter()
        .find(|f| f.id == prepared.file_id)
        .ok_or_else(|| invalid("rd_file"))?;
    Ok(super::preload::Media {
        source: StreamSource::Debrid(
            stream.into(),
            kinora_db::StreamReplay::Debrid {
                id: prepared.id,
                file_id: file.id,
                filename: file.path,
            },
        ),
        size: file.bytes,
    })
}
#[tauri::command]
pub async fn debrid_play(
    service: State<'_, super::stremio::Stremio>,
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    state: State<'_, AppState>,
    request: PlayRequest,
) -> CommandResult<Played> {
    // Resolving and checking the media link can take time. Back must be able to
    // cancel them before a late result replaces the current queue.
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let event = format!("debrid-cancel-{}", request.request_id);
    let listener = app.once(event, move |_| {
        let _ = cancel.send(());
    });
    let resolve = async {
        if let Target::Magnet { torrent } = &request.target
            && let Some(next) = service.next.take(
                state.db.user_id(),
                &request.location,
                &super::preload::Target::Existing {
                    torrent: torrent.clone(),
                },
            )
        {
            return Ok(next);
        }
        resolve(
            &state,
            &request.location,
            request.target,
            request.existing_only,
        )
        .await
    };
    let result = tokio::select! {
        biased;
        _ = cancelled => Err(invalid("rd_cancelled")),
        stream = resolve => stream,
    };
    app.unlisten(listener);
    let super::preload::Media { source, size } = result?;
    let StreamSource::Debrid(_, kinora_db::StreamReplay::Debrid { filename, .. }) = &source else {
        return Err(invalid("rd_file"));
    };
    let filename = filename.clone();
    let result = super::queue::play_catalogue(
        &app,
        &playback,
        request.location,
        source,
        request.title,
        request.previous,
        request.start_paused,
    )
    .await?;
    Ok(Played {
        result,
        filename,
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_only_survives_the_flattened_magnet_request() {
        let mut data = serde_json::json!({
            "requestId":1, "location":"episode", "title":"Test",
            "torrent":{"source":"magnet:?xt=urn:btih:test", "season":1,"episode":2}
        });
        assert!(
            !serde_json::from_value::<PlayRequest>(data.clone())
                .unwrap()
                .existing_only
        );
        data["existingOnly"] = true.into();
        let parsed = serde_json::from_value::<PlayRequest>(data).unwrap();
        assert!(parsed.existing_only && matches!(parsed.target, Target::Magnet { .. }));
    }

    #[test]
    fn replay_targets_the_file_directly_and_cloud_links_stay_private() {
        let request = |target: serde_json::Value| {
            let mut value = serde_json::json!({"requestId":1,"location":"episode","title":"Test"});
            value
                .as_object_mut()
                .unwrap()
                .extend(target.as_object().unwrap().clone());
            serde_json::from_value::<PlayRequest>(value).unwrap().target
        };
        let existing = request(serde_json::json!({"id":"T2", "fileId":9}));
        assert!(matches!(existing, Target::File { id, file_id:9 } if id == "T2"));
        let torrent = request(
            serde_json::json!({"torrent":{"source":"magnet:?xt=urn:btih:test", "season":1,"episode":2}}),
        );
        assert!(matches!(torrent, Target::Magnet{ torrent } if torrent.episode == Some(2)));
        let opened = Played {
            result: OpenResult {
                location: "episode".into(),
                start: 1740.0,
            },
            filename: "test.mkv".into(),
            size: 300000,
        };
        assert_eq!(
            serde_json::to_value(opened).unwrap(),
            serde_json::json!({
                "location":"episode", "start":1740.0, "filename":"test.mkv","size":300000
            })
        );
    }

    #[test]
    fn cached_season_must_include_the_requested_episode() {
        let info: Info = serde_json::from_value(serde_json::json!({
            "status":"downloaded","progress":100,
            "files":[{"id":10,"path":"/Show.S01E01.mkv","bytes":100000,"selected":1},
                     {"id":22,"path":"/Show.S01E02.mkv","bytes":150000,"selected":0}],
            "links":["private"]
        }))
        .unwrap();
        let mut request = TorrentRequest {
            source: "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567".into(),
            filename: None,
            season: Some(1),
            episode: Some(2),
        };
        let (id, _, _) = picked(&info, &request).unwrap();
        assert_eq!(id, 22);
        assert!(!info.can_play(id));
        request.episode = Some(3);
        request.filename = Some(info.files[0].path.clone());
        assert!(picked(&info, &request).is_none());
        request.episode = Some(1);
        assert!(info.can_play(picked(&info, &request).unwrap().0));
    }
}
