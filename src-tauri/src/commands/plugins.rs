//! Installing and managing plugins.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use tauri::State;

use crate::playback::subtitles::SubtitleSelection;
use crate::plugins::{BundledPlugin, PluginOffer, PluginService, PluginView, StreamPlugin};
use crate::{AppState, CommandResult};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamFetchRequest {
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

/// Running stream-provider plugins.
#[tauri::command]
pub async fn stream_plugins(
    plugins: State<'_, Arc<PluginService>>,
) -> CommandResult<Vec<StreamPlugin>> {
    plugins.started().await;
    Ok(plugins.stream_plugins())
}

/// The stream plugin that comes with the app, and whether it is installed.
#[tauri::command]
pub async fn bundled_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
) -> CommandResult<BundledPlugin> {
    plugins.started().await;
    plugins.bundled(&state).await
}

/// Install the stream plugin that comes with the app and turn it on.
#[tauri::command]
pub async fn install_bundled_plugin(
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
) -> CommandResult<PluginView> {
    plugins.install_bundled(&state).await
}

/// Fetch a page for a stream-provider plugin, under its granted hosts.
#[tauri::command]
pub async fn stream_plugin_fetch(
    plugins: State<'_, Arc<PluginService>>,
    id: String,
    request: StreamFetchRequest,
) -> CommandResult<kinora_plugins::FetchedPage> {
    let headers: Vec<(String, String)> = request.headers.into_iter().collect();
    plugins.stream_fetch(&id, &request.url, &headers).await
}

#[derive(Deserialize)]
pub struct StreamDownload {
    plugin: String,
    url: String,
    language: String,
    name: String,
    target: SubtitleSelection,
}

/// Download a subtitle a stream plugin found and load it into the player.
/// Returns the saved file's path.
#[tauri::command]
pub async fn load_stream_subtitle(
    request: StreamDownload,
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    playback: State<'_, crate::playback::PlaybackService>,
) -> CommandResult<String> {
    let StreamDownload {
        plugin,
        url,
        language,
        name,
        target,
    } = request;
    provider_allowed(&state, &plugin).await?;
    let target = playback.subtitle_target(target)?;
    let page = plugins.stream_subtitle(&plugin, &url).await?;
    let head = page.body.trim_start();
    let format = if head.starts_with("WEBVTT") {
        kinora_plugins::SubtitleFormat::Vtt
    } else if head.starts_with("[Script Info]") {
        kinora_plugins::SubtitleFormat::Ass
    } else {
        kinora_plugins::SubtitleFormat::Srt
    };
    let text = kinora_plugins::check_subtitle(page.body.as_bytes(), format)
        .map_err(crate::CommandError::Invalid)?;
    let dir = state.paths.subtitle_cache();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| crate::CommandError::Internal(e.to_string()))?;
    let lang: String = language
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(12)
        .collect::<String>()
        .to_ascii_lowercase();
    let lang = if lang.is_empty() {
        "und".to_string()
    } else {
        lang
    };
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    name.hash(&mut h);
    let path = dir.join(format!(
        "{plugin}-{:016x}.{lang}.{}",
        h.finish(),
        format.extension()
    ));
    tokio::fs::write(&path, text)
        .await
        .map_err(|e| crate::CommandError::Internal(e.to_string()))?;
    let path_string = path.to_string_lossy().into_owned();
    playback
        .attach_subtitle(&state, &target, &path_string)
        .await?;
    Ok(path_string)
}

/// Return the selected filename without starting the video transfer.
#[tauri::command]
pub async fn inspect_stream_torrent(
    torrents: State<'_, kinora_torrent::TorrentService>,
    request: kinora_torrent::TorrentRequest,
) -> CommandResult<String> {
    torrents
        .inspect(&request)
        .await
        .map_err(|e| crate::CommandError::Invalid(e.to_string()))
}

/// Optional background work. The foreground Play command shares the listing
/// and takes ownership of the file even if the read is still in progress.
#[tauri::command]
pub async fn preload_stream_torrent(
    app: tauri::AppHandle,
    torrents: State<'_, kinora_torrent::TorrentService>,
    request: kinora_torrent::TorrentRequest,
    request_id: u32,
    budget_mib: Option<u32>,
) -> CommandResult<()> {
    use tauri::Listener;
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(format!("preload-cancel-{request_id}"), move |_| {
        let _ = cancel.send(());
    });
    let result = torrents
        .preload_with_limit(&request, cancelled, budget_mib)
        .await;
    app.unlisten(listener);
    result.map_err(|e| crate::CommandError::Invalid(e.to_string()))
}

/// A cancelled Play request may receive a URL that never reaches mpv.
#[tauri::command]
pub async fn retire_stream_torrent(
    torrents: State<'_, kinora_torrent::TorrentService>,
    url: String,
) -> CommandResult<()> {
    torrents.retire(&url).await;
    Ok(())
}

/// The UI sends only the stable catalogue identity. A stale title or
/// a non-torrent source cannot start a torrent or expose its private URL.
#[tauri::command]
pub async fn torrent_readiness(
    playback: State<'_, crate::playback::PlaybackService>,
    torrents: State<'_, kinora_torrent::TorrentService>,
    location: String,
) -> CommandResult<Option<kinora_torrent::Readiness>> {
    let Some(source) = playback.active_stream_url(&location) else {
        return Ok(None);
    };
    Ok(torrents.readiness(&source).await)
}

/// Open a magnet link or torrent URL in Kinora's built-in BitTorrent client.
#[tauri::command]
pub async fn stream_plugin_torrent(
    state: State<'_, AppState>,
    location: Option<String>,
    torrents: State<'_, kinora_torrent::TorrentService>,
    request: kinora_torrent::TorrentRequest,
) -> CommandResult<kinora_torrent::TorrentStream> {
    let progress = async {
        match location.filter(|key| key.starts_with("kinora-stream://v1/")) {
            Some(key) => state
                .db
                .get_position(&key)
                .await
                .ok()
                .flatten()
                .and_then(|p| Some((p.position_ms, p.duration_ms?))),
            None => None,
        }
    };
    torrents
        .open_with_progress(&request, progress)
        .await
        .map_err(|e| crate::CommandError::Invalid(e.to_string()))
}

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

async fn provider_allowed(state: &AppState, plugin: &str) -> CommandResult<()> {
    if state
        .settings
        .read()
        .await
        .subtitles
        .providers
        .as_ref()
        .is_some_and(|ids| !ids.iter().any(|id| id == plugin))
    {
        return Err(crate::CommandError::Invalid(
            "Enable this subtitle provider in Settings first.".into(),
        ));
    }
    Ok(())
}

/// Ask one running subtitle plugin for subtitles.
#[tauri::command]
pub async fn search_plugin_subtitles(
    state: State<'_, AppState>,
    plugin: String,
    plugins: State<'_, Arc<PluginService>>,
    query: kinora_plugins::SubtitleQuery,
) -> CommandResult<Vec<crate::plugins::PluginSubtitle>> {
    provider_allowed(&state, &plugin).await?;
    plugins.search_subtitles(&plugin, &query).await
}

/// Download a subtitle a plugin offered and load it into the player.
/// Returns the saved file's path.
#[tauri::command]
pub async fn load_plugin_subtitle(
    target: SubtitleSelection,
    state: State<'_, AppState>,
    plugins: State<'_, Arc<PluginService>>,
    playback: State<'_, crate::playback::PlaybackService>,
    plugin: String,
    id: String,
) -> CommandResult<String> {
    provider_allowed(&state, &plugin).await?;
    let target = playback.subtitle_target(target)?;
    let path = plugins.fetch_subtitle(&state, &plugin, &id).await?;
    let path = path.to_string_lossy().into_owned();
    playback.attach_subtitle(&state, &target, &path).await?;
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
