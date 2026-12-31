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
    collections::{HashMap, VecDeque},
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Listener, State};
use tokio::sync::Mutex;

fn invalid(code: &str) -> CommandError {
    CommandError::Invalid(code.into())
}
const PLAY_TTL: Duration = Duration::from_secs(180);
const LIST_TTL: Duration = Duration::from_secs(30);

struct Results {
    user: i64,
    generation: u64,
    addon: String,
    video: String,
    fetched: Instant,
    sources: Vec<Source>,
}

impl Results {
    fn reusable(&self, user: i64, generation: u64, id: &str, video: &str, ttl: Duration) -> bool {
        self.user == user
            && self.generation == generation
            && self.addon == id
            && self.video == video
            && self.fetched.elapsed() < ttl
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Lookup {
    user: i64,
    generation: u64,
    addon: String,
    video: String,
}

#[derive(Default)]
pub struct Stremio {
    pub(super) next: super::preload::Slot,
    pending: Mutex<HashMap<Lookup, Weak<Mutex<()>>>>,
    generation: AtomicU64,
    results: Mutex<VecDeque<Results>>,
    edit: Mutex<()>,
}

async fn read(state: &AppState) -> CommandResult<Vec<Addon>> {
    let name = crate::profiles::credential(
        state.paths.root(),
        format!("stremio-{}", state.db.user_id()),
    );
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
    let name = crate::profiles::credential(
        state.paths.root(),
        format!("stremio-{}", state.db.user_id()),
    );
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
    service.invalidate().await;
    Ok(list)
}

impl Stremio {
    async fn invalidate(&self) {
        self.next.clear();
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.results.lock().await.clear();
    }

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
        self.invalidate().await;
        Ok(list)
    }

    // The source picker, autoplay and resume can need the same results.
    // Wait only on that episode. A cancelled request releases its guard.
    async fn gate(&self, key: Lookup) -> Arc<Mutex<()>> {
        let mut pending = self.pending.lock().await;
        pending.retain(|_, gate| gate.strong_count() > 0);
        if let Some(active) = pending.get(&key).and_then(Weak::upgrade) {
            return active;
        }
        let gate = Arc::new(Mutex::new(()));
        pending.insert(key, Arc::downgrade(&gate));
        gate
    }

    async fn lookup(
        &self,
        state: &AppState,
        id: &str,
        video: &str,
        ttl: Duration,
    ) -> CommandResult<Vec<Source>> {
        let user = state.db.user_id();
        let generation = self.generation.load(Ordering::Acquire);
        let _guard = self
            .gate(Lookup {
                user,
                generation,
                addon: id.to_owned(),
                video: video.to_owned(),
            })
            .await
            .lock_owned()
            .await;
        if generation != self.generation.load(Ordering::Acquire) {
            return Err(invalid("addon_removed"));
        }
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
        // Always check installation and credentials before reusing a signed link.
        if !ttl.is_zero()
            && let Some(r) = self
                .results
                .lock()
                .await
                .iter()
                .find(|r| r.reusable(user, generation, id, video, ttl))
        {
            return Ok(r.sources.clone());
        }
        let sources = addon
            .streams(token.as_deref(), video)
            .await
            .map_err(invalid)?;
        let mut cache = self.results.lock().await;
        // An installation may have changed accounts during the request.
        if generation != self.generation.load(Ordering::Acquire) {
            return Err(invalid("addon_removed"));
        }
        cache.retain(|r| {
            !(r.user == user && r.addon == id && r.video == video) && r.fetched.elapsed() < PLAY_TTL
        });
        // An empty answer can change as a transfer becomes available.
        if sources.is_empty() {
            return Ok(sources);
        }
        cache.truncate(7);
        cache.push_front(Results {
            user,
            generation,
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
    app: AppHandle,
    request_id: Option<u32>,
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    id: String,
    video: String,
    refresh: Option<bool>,
) -> CommandResult<Vec<Source>> {
    let ttl = if refresh.unwrap_or(false) {
        Duration::ZERO
    } else {
        LIST_TTL
    };
    let lookup = service.lookup(&state, &id, &video, ttl);
    let Some(request) = request_id else {
        return lookup.await;
    };
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(format!("stremio-lookup-cancel-{request}"), move |_| {
        let _ = cancel.send(());
    });
    let result = tokio::select! {
        biased;
        _ = cancelled => Err(invalid("rd_cancelled")),
        result = lookup => result,
    };
    app.unlisten(listener);
    result
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    request_id: u32,
    replay: StreamReplay,
    location: String,
    title: String,
    previous: Option<String>,
    #[serde(default)]
    start_paused: bool,
}

// Validate a direct alternative before changing the queue or adopting a
// legacy resume position. The caller checks cancellation after this probe.
#[tauri::command]
pub async fn check_play_source(
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    source: String,
) -> CommandResult<()> {
    if service.next.checked(state.db.user_id(), &source) {
        return Ok(());
    }
    kinora_network::stremio::check_play_source(&source)
        .await
        .map_err(invalid)
}

pub(super) async fn resolve(
    state: &AppState,
    service: &Stremio,
    replay: &StreamReplay,
    location: &str,
    speculative: bool,
) -> CommandResult<StreamSource> {
    let StreamReplay::Stremio {
        addon, video, key, ..
    } = replay
    else {
        return Err(invalid("addon_source"));
    };

    let mut refresh = false;
    loop {
        let ttl = if refresh { Duration::ZERO } else { PLAY_TTL };
        let list = service.lookup(state, addon, video, ttl).await?;
        let source = list
            .iter()
            .find(|s| &s.key == key && s.hash.is_none())
            .ok_or_else(|| invalid("addon_source"))?;
        if speculative && !source.cached {
            return Err(invalid("addon_source"));
        }
        if let Some(episode) = kinora_torrent::Episode::from_location(location)
            && episode.matches_filename(&source.filename) == Some(false)
        {
            return Err(invalid("rd_episode"));
        }
        match source.open().await {
            // Signed URLs may expire while the source list is open.
            // Retry only the exact selection, never an adjacent episode.
            Err("rd_access" | "rd_expired") if !refresh => {
                refresh = true;
            }
            Err(code) => {
                // Preserve terminal errors. Turning a rate limit or an
                // account problem into a dead link would cause retries.
                return Err(invalid(if source.cached {
                    code
                } else {
                    match code {
                        "rd_access" | "rd_auth" => "addon_auth",
                        "rd_limit" => "addon_limit",
                        "rd_expired" | "rd_range" | "rd_content" | "addon_source" => "addon_source",
                        _ => "addon_network",
                    }
                }));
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
}
#[tauri::command]
pub async fn stremio_play(
    app: AppHandle,
    state: State<'_, AppState>,
    service: State<'_, Stremio>,
    playback: State<'_, PlaybackService>,
    request: Request,
) -> CommandResult<OpenResult> {
    let resolve = async {
        if let Some(next) = service.next.take(
            state.db.user_id(),
            &request.location,
            &super::preload::Target::Addon {
                replay: request.replay.clone(),
            },
        ) {
            return Ok(next.source);
        }
        resolve(&state, &service, &request.replay, &request.location, false).await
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
        request.location,
        result?,
        request.title,
        request.previous,
        request.start_paused,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_identical_lookups_share_the_same_wait() {
        let service = Stremio::default();
        let key = |user, generation, video: &str| Lookup {
            user,
            generation,
            addon: "addon".to_string(),
            video: video.to_string(),
        };
        let first = service.gate(key(1, 2, "ep1")).await.lock_owned().await;
        let same = service.gate(key(1, 2, "ep1")).await;
        assert!(same.try_lock().is_err());
        for independent in [key(1, 2, "ep2"), key(2, 2, "ep1"), key(1, 3, "ep1")] {
            assert!(service.gate(independent).await.try_lock().is_ok());
        }
        drop(first);
        assert!(same.try_lock().is_ok());
        drop(same);
        let _another = service.gate(key(1, 2, "ep3")).await;
        assert_eq!(service.pending.lock().await.len(), 1);
    }

    #[test]
    fn source_list_reuse_respects_account_episode_and_refresh() {
        let mut results = Results {
            user: 1,
            generation: 3,
            addon: "provider".into(),
            video: "tt1234567:1:2".into(),
            fetched: Instant::now(),
            sources: Vec::new(),
        };
        let video = "tt1234567:1:2";
        assert!(results.reusable(1, 3, "provider", video, LIST_TTL));
        assert!(!results.reusable(2, 3, "provider", video, LIST_TTL));
        assert!(!results.reusable(1, 4, "provider", video, LIST_TTL));
        assert!(!results.reusable(1, 3, "another", video, LIST_TTL));
        assert!(!results.reusable(1, 3, "provider", "tt1234567:1:3", LIST_TTL));
        assert!(!results.reusable(1, 3, "provider", video, Duration::ZERO));
        results.fetched -= LIST_TTL;
        assert!(!results.reusable(1, 3, "provider", video, LIST_TTL));
        assert!(results.reusable(1, 3, "provider", video, PLAY_TTL));
        results.fetched -= PLAY_TTL;
        assert!(!results.reusable(1, 3, "provider", video, PLAY_TTL));
    }
}
