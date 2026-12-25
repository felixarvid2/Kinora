//! Keep configured manifests in the OS keychain and signed links in memory.
//! A bookmark names an installed add-on, video and result, never a URL.
use crate::{
    AppState, CommandError, CommandResult,
    playback::{OpenResult, PlaybackService, StreamSource},
};
use kinora_db::StreamReplay;
use kinora_network::{
    CredentialStore, KeyringStore,
    stremio::{Addon, Installed, Source},
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Listener, State};
use tokio::sync::Mutex;

fn invalid(code: &str) -> CommandError {
    CommandError::Invalid(code.into())
}
struct Results {
    addon: String,
    video: String,
    fetched: Instant,
    sources: Vec<Source>,
}

#[derive(Default)]
pub struct Stremio {
    results: Mutex<VecDeque<Results>>,
    edit: Mutex<()>,
}

async fn read(state: &AppState) -> CommandResult<Vec<Addon>> {
    let name = format!("stremio-{}", state.db.user_id());
    tokio::task::spawn_blocking(move || {
        match KeyringStore.get(&name).map_err(|_| invalid("rd_store"))? {
            Some(data) => serde_json::from_str(&data).map_err(|_| invalid("rd_store")),
            None => Ok(Vec::new()),
        }
    })
    .await
    .map_err(|_| invalid("rd_store"))?
}

async fn write(state: &AppState, addons: Vec<Addon>) -> CommandResult<Vec<Installed>> {
    let name = format!("stremio-{}", state.db.user_id());
    tokio::task::spawn_blocking(move || {
        if addons.is_empty() {
            KeyringStore.delete(&name)
        } else {
            KeyringStore.set(
                &name,
                &serde_json::to_string(&addons).map_err(|_| invalid("rd_store"))?,
            )
        }
        .map_err(|_| invalid("rd_store"))?;
        Ok(addons.into_iter().map(|a| a.info).collect())
    })
    .await
    .map_err(|_| invalid("rd_store"))?
}

#[tauri::command]
pub async fn stremio_list(state: State<'_, AppState>) -> CommandResult<Vec<Installed>> {
    Ok(read(&state).await?.into_iter().map(|a| a.info).collect())
}

#[tauri::command]
pub async fn stremio_install(
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    manifest: Option<String>,
    torrentio: bool,
) -> CommandResult<Vec<Installed>> {
    if torrentio == manifest.is_some() {
        return Err(invalid("addon_url"));
    }
    let token = if torrentio {
        super::debrid::stored(&state).await?
    } else {
        None
    };
    let mut addon = Addon::install(manifest.as_deref(), token.as_deref())
        .await
        .map_err(invalid)?;
    let _guard = service.edit.lock().await;
    let mut list = read(&state).await?;
    // Revalidating the same installation must not break saved positions.
    if let Some(index) = list.iter().position(|a| addon.replaces(a)) {
        addon.info.id = list.remove(index).info.id;
    }
    if list.len() >= 8 {
        return Err(invalid("addon_full"));
    }
    list.push(addon);
    let list = write(&state, list).await?;
    service.results.lock().await.clear();
    Ok(list)
}

impl Stremio {
    pub(super) async fn remove(
        &self,
        state: &AppState,
        id: Option<&str>,
    ) -> CommandResult<Vec<Installed>> {
        let _guard = self.edit.lock().await;
        let mut list = read(state).await?;
        let before = list.len();
        list.retain(|a| !id.map_or(a.info.torrentio, |id| a.info.id == id));
        if list.len() == before {
            return Ok(list.into_iter().map(|a| a.info).collect());
        }
        let list = write(state, list).await?;
        self.results.lock().await.clear();
        Ok(list)
    }

    async fn lookup(
        &self,
        state: &AppState,
        id: &str,
        video: &str,
        refresh: bool,
    ) -> CommandResult<Vec<Source>> {
        let addon = read(state)
            .await?
            .into_iter()
            .find(|a| a.info.id == id)
            .ok_or_else(|| invalid("addon_removed"))?;
        let token = if addon.info.torrentio {
            Some(
                super::debrid::stored(state)
                    .await?
                    .ok_or_else(|| invalid("rd_auth"))?,
            )
        } else {
            None
        };
        if !addon.authorized(token.as_deref()) {
            return Err(invalid("rd_auth"));
        }
        let same = |r: &Results| r.addon == id && r.video == video;
        if !refresh
            && let Some(r) = self
                .results
                .lock()
                .await
                .iter()
                .find(|r| same(r) && r.fetched.elapsed() < Duration::from_secs(180))
        {
            return Ok(r.sources.clone());
        }
        let sources = addon
            .streams(token.as_deref(), video)
            .await
            .map_err(invalid)?;
        let mut cache = self.results.lock().await;
        cache.retain(|r| !same(r) && r.fetched.elapsed() < Duration::from_secs(180));
        cache.truncate(7);
        cache.push_front(Results {
            addon: id.into(),
            video: video.into(),
            sources: sources.clone(),
            fetched: Instant::now(),
        });
        Ok(sources)
    }
}

#[tauri::command]
pub async fn stremio_remove(
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    id: String,
) -> CommandResult<Vec<Installed>> {
    service.remove(&state, Some(&id)).await
}

#[tauri::command]
pub async fn stremio_streams(
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    id: String,
    video: String,
) -> CommandResult<Vec<Source>> {
    service.lookup(&state, &id, &video, true).await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    request_id: u32,
    replay: StreamReplay,
    location: String,
    title: String,
    previous: Option<String>,
}

#[tauri::command]
pub async fn stremio_play(
    app: AppHandle,
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    playback: State<'_, PlaybackService>,
    request: Request,
) -> CommandResult<OpenResult> {
    let StreamReplay::Stremio {
        addon, video, key, ..
    } = &request.replay
    else {
        return Err(invalid("addon_source"));
    };
    let resolve = async {
        let mut refresh = false;
        loop {
            let list = service.lookup(&state, addon, video, refresh).await?;
            let source = list
                .iter()
                .find(|s| &s.key == key && s.hash.is_none())
                .ok_or_else(|| invalid("addon_source"))?;
            match source.open().await {
                // Signed URLs may expire while the source list is open.
                // Retry only the exact selection, never an adjacent episode.
                Err("rd_access" | "rd_expired") if !refresh => {
                    refresh = true;
                }
                Err(code) => {
                    return Err(invalid(if source.cached { code } else { "addon_source" }));
                }
                Ok(proxy) => {
                    let replay = StreamReplay::Stremio {
                        addon: addon.clone(),
                        video: video.clone(),
                        key: key.clone(),
                        filename: source.filename.clone(),
                        cached: source.cached,
                    };
                    return Ok(StreamSource::Debrid(proxy.into(), replay));
                }
            }
        }
    };
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(
        format!("stremio-cancel-{}", request.request_id),
        move |_| {
            let _ = cancel.send(());
        },
    );
    let result = tokio::select! {biased;
        _=cancelled=>Err(invalid("rd_cancelled")),
        stream=tokio::time::timeout(Duration::from_secs(45),resolve)=>stream.unwrap_or_else(|_|Err(invalid("addon_network"))),
    };
    app.unlisten(listener);
    super::queue::play_catalogue(
        &app,
        &playback,
        &state,
        request.location,
        result?,
        request.title,
        request.previous,
    )
    .await
}
