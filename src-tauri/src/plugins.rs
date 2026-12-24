//! Installed plugins: installing with the permissions the user ticked,
//! loading them at start, and asking metadata plugins during "Fix match".
//!
//! A plugin is installed by copying its manifest and component (nothing
//! else) into `plugins/<id>/` below the data folder. It is compiled and
//! checked before it is recorded, so a broken plugin is never installed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kinora_metadata::{Candidate, Details, LookupKind};
use kinora_plugins::{
    ActionItem, ActionOutcome, FetchedPage, ItemAction, Limits, LoadedPlugin, MANIFEST_FILE,
    MAX_COMPONENT_BYTES, Manifest, MediaKind, Permission, PluginHost, PluginKind, SearchQuery,
    SubtitleQuery, SubtitleResult, valid_id,
};
use serde::Serialize;
use tauri::http::{HeaderValue, Response, StatusCode, header};

use crate::{AppState, CommandError, CommandResult};

/// How long "Fix match" waits for one plugin.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an item action plugin gets to list or run an action.
const ACTION_TIMEOUT: Duration = Duration::from_secs(15);
/// Prefix of the provider name plugin candidates carry.
pub const PROVIDER_PREFIX: &str = "plugin:";
const MAX_MANIFEST_BYTES: u64 = 64 << 10;

/// Open Streams, which comes with the app: a phone has no good way to unpack
/// a plugin into a folder (see `plugins/open-streams/README.md`).
const BUNDLED_MANIFEST: &str = include_str!("../../plugins/open-streams/kinora-plugin.toml");
const BUNDLED_SCRIPT: &str = include_str!("../../plugins/open-streams/plugin.js");
/// How long the Streams page waits for the plugins that load at start.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// A poster a plugin offered: the plugin that may fetch it, and its URL.
pub type PluginPoster = (Arc<LoadedPlugin>, String);

/// A plugin folder about to be installed, as the install dialog shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginOffer {
    pub path: String,
    pub manifest: Manifest,
    /// Every permission it asks for, e.g. `network:api.example.org`.
    pub requested: Vec<String>,
    /// The version already installed under the same id, if any.
    pub installed_version: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub kind: PluginKind,
    pub enabled: bool,
    pub requested: Vec<String>,
    pub granted: Vec<String>,
    /// `running`, `disabled` or `failed`.
    pub status: &'static str,
    pub error: Option<String>,
}

/// The stream plugin that comes with the app, as the Streams page offers it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundledPlugin {
    pub manifest: Manifest,
    /// What installing it allows, e.g. `network:*`.
    pub requested: Vec<String>,
    /// The installed one, whether it runs or not.
    pub installed: Option<PluginView>,
    /// The app has a newer version than the one installed.
    pub newer: bool,
}

#[derive(Default)]
pub struct PluginService {
    /// True once the plugins installed before have been loaded, or tried.
    started: tokio::sync::watch::Sender<bool>,
    host: OnceLock<PluginHost>,
    loaded: Mutex<HashMap<String, Arc<LoadedPlugin>>>,
    errors: Mutex<HashMap<String, String>>,
    /// The candidates plugins offered in recent searches, by (plugin,
    /// candidate id), so the one the user picks can be applied.
    offered: Mutex<HashMap<(String, String), kinora_plugins::Candidate>>,
    /// The subtitles plugins offered in recent searches, by (plugin, id).
    offered_subtitles: Mutex<HashMap<(String, String), SubtitleResult>>,
    /// The actions plugins offered, by (plugin, action id, item id).
    offered_actions: Mutex<HashSet<(String, String, i64)>>,
    /// Links actions returned that the user has not opened yet.
    offered_links: Mutex<HashSet<String>>,
}

/// An action a plugin offers for an item, with the plugin it came from.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginAction {
    pub plugin: String,
    pub plugin_name: String,
    #[serde(flatten)]
    pub action: ItemAction,
}

/// A subtitle a plugin found, with the plugin it came from.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSubtitle {
    pub plugin: String,
    pub plugin_name: String,
    #[serde(flatten)]
    pub subtitle: SubtitleResult,
}

/// A running stream-provider plugin, as the Streams page sees it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn io(e: std::io::Error) -> CommandError {
    CommandError::Internal(e.to_string())
}

fn plugin_error(e: kinora_plugins::PluginError) -> CommandError {
    CommandError::Invalid(e.to_string())
}

/// Every permission a plugin asks for, e.g. `network:api.example.org`.
fn requested(manifest: &Manifest) -> Vec<String> {
    manifest
        .requested()
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Whether version `a` comes after `b`, by the numbers before any suffix.
fn is_newer(a: &str, b: &str) -> bool {
    let numbers = |v: &str| -> Vec<u64> {
        let mut n: Vec<u64> = v
            .split(['-', '+'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect();
        while n.last() == Some(&0) {
            n.pop();
        }
        n
    };
    numbers(a) > numbers(b)
}

fn parse_permissions(granted: &[String]) -> CommandResult<Vec<Permission>> {
    granted
        .iter()
        .map(|p| p.parse::<Permission>().map_err(plugin_error))
        .collect()
}

impl PluginService {
    fn host(&self) -> CommandResult<&PluginHost> {
        if let Some(h) = self.host.get() {
            return Ok(h);
        }
        let host = PluginHost::new(Limits::default()).map_err(plugin_error)?;
        Ok(self.host.get_or_init(|| host))
    }

    fn folder(state: &AppState, id: &str) -> CommandResult<PathBuf> {
        // Ids come from checked manifests, but this one may come from the
        // interface: nothing but a plugin id names a folder here.
        if !valid_id(id) {
            return Err(CommandError::Invalid(format!("bad plugin id {id:?}")));
        }
        Ok(state.paths.plugins().join(id))
    }

    /// Load every enabled plugin. Failures are kept for the plugin list.
    pub async fn load_installed(&self, state: &AppState) {
        self.load_enabled(state).await;
        self.started.send_replace(true);
    }

    /// Wait until the plugins installed before have been loaded, so that a
    /// page opened right at the start does not find them missing.
    pub async fn started(&self) {
        let mut started = self.started.subscribe();
        let _ = tokio::time::timeout(START_TIMEOUT, started.wait_for(|s| *s)).await;
    }

    async fn load_enabled(&self, state: &AppState) {
        let installed = match state.db.plugins().await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(error = %e, "could not list plugins");
                return;
            }
        };
        for p in installed.into_iter().filter(|p| p.enabled) {
            if let Err(e) = self.load(state, &p.id, &p.granted_permissions).await {
                tracing::warn!(plugin = %p.id, error = %e, "plugin not loaded");
            }
        }
    }

    async fn load(&self, state: &AppState, id: &str, granted: &[String]) -> CommandResult<()> {
        let dir = Self::folder(state, id)?;
        let result = self.load_dir(&dir, granted).await;
        match &result {
            Ok(plugin) if plugin.manifest().id != id => {
                let message = format!("the folder holds {}, not {id}", plugin.manifest().id);
                lock(&self.errors).insert(id.to_string(), message.clone());
                return Err(CommandError::Invalid(message));
            }
            Ok(plugin) => {
                lock(&self.errors).remove(id);
                lock(&self.loaded).insert(id.to_string(), Arc::clone(plugin));
            }
            Err(e) => {
                lock(&self.errors).insert(id.to_string(), e.to_string());
            }
        }
        result.map(|_| ())
    }

    async fn load_dir(&self, dir: &Path, granted: &[String]) -> CommandResult<Arc<LoadedPlugin>> {
        let granted = parse_permissions(granted)?;
        let host = self.host()?.clone();
        let dir = dir.to_path_buf();
        // Compiling takes a moment; keep it off the async threads.
        tokio::task::spawn_blocking(move || host.load(&dir, &granted).map(Arc::new))
            .await
            .map_err(|e| CommandError::Invalid(e.to_string()))?
            .map_err(plugin_error)
    }

    /// Read a plugin folder's manifest for the install dialog. None of the
    /// plugin's code is compiled or run.
    pub async fn inspect(&self, state: &AppState, path: &str) -> CommandResult<PluginOffer> {
        let dir = PathBuf::from(path);
        let manifest = tokio::task::spawn_blocking(move || Manifest::read(&dir))
            .await
            .map_err(|e| CommandError::Internal(e.to_string()))?
            .map_err(plugin_error)?;
        let installed_version = state.db.plugin(&manifest.id).await?.map(|p| p.version);
        Ok(PluginOffer {
            path: path.to_string(),
            requested: requested(&manifest),
            manifest,
            installed_version,
        })
    }

    /// Install (or update) the plugin in `path` with exactly `granted`.
    /// `expected_id` is the id the install dialog showed: the copy that is
    /// installed must carry it, so a folder changed after the dialog read
    /// it is not installed under the user's grant.
    pub async fn install(
        &self,
        state: &AppState,
        path: &str,
        expected_id: &str,
        granted: Vec<String>,
    ) -> CommandResult<PluginView> {
        let target = Self::folder(state, expected_id)?;
        let id = expected_id.to_string();
        let root = state.paths.plugins();
        let staging = root.join(format!(".{id}.new"));
        let source = PathBuf::from(path);
        let staged = staging.clone();
        let copied = tokio::task::spawn_blocking(move || stage(&source, &root, &staged))
            .await
            .map_err(|e| CommandError::Internal(e.to_string()))?;
        let manifest = match copied {
            Ok(m) if m.id == id => m,
            Ok(m) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(CommandError::Invalid(format!(
                    "the folder now holds {}, not {id}: open it again",
                    m.id
                )));
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(e);
            }
        };
        // Compile and check the copy before anything is recorded.
        let plugin = match self.load_dir(&staging, &granted).await {
            Ok(p) => p,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(e);
            }
        };
        let json =
            serde_json::to_value(&manifest).map_err(|e| CommandError::Invalid(e.to_string()))?;
        if let Err(e) = state
            .db
            .save_plugin(&id, &manifest.version, &json, &granted)
            .await
        {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e.into());
        }
        lock(&self.loaded).remove(&id);
        let swap = tokio::task::spawn_blocking({
            let (staging, target) = (staging.clone(), target.clone());
            move || -> std::io::Result<()> {
                if target.exists() {
                    std::fs::remove_dir_all(&target)?;
                }
                std::fs::rename(&staging, &target)
            }
        })
        .await
        .map_err(|e| CommandError::Internal(e.to_string()))?;
        if let Err(e) = swap {
            let _ = std::fs::remove_dir_all(&staging);
            lock(&self.errors).insert(id.clone(), format!("not installed: {e}"));
            return Err(io(e));
        }
        lock(&self.errors).remove(&id);
        lock(&self.loaded).insert(id.clone(), plugin);
        tracing::info!(plugin = %id, ?granted, "plugin installed");
        self.view(state, &id).await
    }

    /// The stream plugin that comes with the app.
    pub async fn bundled(&self, state: &AppState) -> CommandResult<BundledPlugin> {
        let manifest = Manifest::parse(BUNDLED_MANIFEST).map_err(plugin_error)?;
        let installed = match state.db.plugin(&manifest.id).await? {
            Some(p) => Some(self.view(state, &p.id).await?),
            None => None,
        };
        Ok(BundledPlugin {
            requested: requested(&manifest),
            newer: installed
                .as_ref()
                .is_some_and(|p| is_newer(&manifest.version, &p.version)),
            installed,
            manifest,
        })
    }

    /// Install the stream plugin that comes with the app, with everything it
    /// asks for (the page says what that is beside the button), and turn it
    /// on. One that is installed and newer than the app's is kept.
    pub async fn install_bundled(&self, state: &AppState) -> CommandResult<PluginView> {
        let bundled = self.bundled(state).await?;
        let id = &bundled.manifest.id;
        if let Some(p) = &bundled.installed
            && is_newer(&p.version, &bundled.manifest.version)
            && let folder = Self::folder(state, id)?
            && let Ok(own) = Manifest::read(&folder)
        {
            let path = folder.to_string_lossy();
            return self.install(state, &path, id, requested(&own)).await;
        }
        let root = state.paths.plugins();
        let folder = root.join(format!(".{id}.bundled"));
        let write = {
            let folder = folder.clone();
            let component = bundled.manifest.component.clone();
            move || -> std::io::Result<()> {
                std::fs::create_dir_all(&folder)?;
                std::fs::write(folder.join(MANIFEST_FILE), BUNDLED_MANIFEST)?;
                std::fs::write(folder.join(component), BUNDLED_SCRIPT)
            }
        };
        let written = tokio::task::spawn_blocking(write)
            .await
            .map_err(|e| CommandError::Internal(e.to_string()))?;
        let result = match written {
            Ok(()) => {
                self.install(state, &folder.to_string_lossy(), id, bundled.requested)
                    .await
            }
            Err(e) => Err(io(e)),
        };
        let _ = std::fs::remove_dir_all(&folder);
        result
    }

    pub async fn list(&self, state: &AppState) -> CommandResult<Vec<PluginView>> {
        let mut out = Vec::new();
        for p in state.db.plugins().await? {
            out.push(self.view(state, &p.id).await?);
        }
        Ok(out)
    }

    async fn view(&self, state: &AppState, id: &str) -> CommandResult<PluginView> {
        let p = state
            .db
            .plugin(id)
            .await?
            .ok_or_else(|| CommandError::NotFound(format!("plugin {id}")))?;
        let manifest: Option<Manifest> = serde_json::from_value(p.manifest.clone()).ok();
        let error = lock(&self.errors).get(id).cloned();
        let running = lock(&self.loaded).contains_key(id);
        let m = manifest.as_ref();
        Ok(PluginView {
            id: p.id.clone(),
            name: m.map(|m| m.name.clone()).unwrap_or_else(|| p.id.clone()),
            version: p.version,
            description: m.map(|m| m.description.clone()).unwrap_or_default(),
            author: m.map(|m| m.author.clone()).unwrap_or_default(),
            kind: m.map(|m| m.kind).unwrap_or(PluginKind::MetadataProvider),
            enabled: p.enabled,
            requested: m.map(requested).unwrap_or_default(),
            granted: p.granted_permissions,
            status: if !p.enabled {
                "disabled"
            } else if running {
                "running"
            } else {
                "failed"
            },
            error: if p.enabled { error } else { None },
        })
    }

    pub async fn set_enabled(
        &self,
        state: &AppState,
        id: &str,
        enabled: bool,
    ) -> CommandResult<PluginView> {
        state.db.set_plugin_enabled(id, enabled).await?;
        if enabled {
            let granted = state
                .db
                .plugin(id)
                .await?
                .map(|p| p.granted_permissions)
                .unwrap_or_default();
            // A failure shows in the list; the plugin stays enabled.
            let _ = self.load(state, id, &granted).await;
        } else {
            lock(&self.loaded).remove(id);
            lock(&self.errors).remove(id);
        }
        self.view(state, id).await
    }

    /// Running stream-provider plugins.
    pub fn stream_plugins(&self) -> Vec<StreamPlugin> {
        let mut out: Vec<StreamPlugin> = lock(&self.loaded)
            .values()
            .filter(|p| p.manifest().kind == PluginKind::StreamProvider)
            .map(|p| StreamPlugin {
                id: p.manifest().id.clone(),
                name: p.manifest().name.clone(),
                version: p.manifest().version.clone(),
                description: p.manifest().description.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn stream_plugin(&self, id: &str) -> CommandResult<Arc<LoadedPlugin>> {
        let plugin = lock(&self.loaded)
            .get(id)
            .cloned()
            .ok_or_else(|| CommandError::Invalid(format!("the plugin {id} is not running")))?;
        if plugin.manifest().kind != PluginKind::StreamProvider {
            return Err(CommandError::Invalid(format!(
                "{id} is not a stream plugin"
            )));
        }
        Ok(plugin)
    }

    /// A stream plugin's script as the page loads it: it leaves a function in
    /// `__kinoraStreamPlugins` that runs the script with its `host`.
    fn stream_script(&self, id: &str) -> CommandResult<String> {
        let plugin = self.stream_plugin(id)?;
        let script = plugin
            .script()
            .ok_or_else(|| CommandError::Invalid("the stream plugin has no script".into()))?;
        let id = serde_json::Value::from(id);
        Ok(format!(
            "(window.__kinoraStreamPlugins ??= {{}})[{id}] = function (host) {{\n{script}\nreturn KinoraOpenStreamsPlugin;\n}};\n"
        ))
    }

    /// Answer the page's request for `kinora-plugin://localhost/<id>`. The
    /// content security policy forbids evaluating strings as code, so the page
    /// loads a stream plugin's script from here: only one that is running.
    pub fn serve_script(&self, path: &str) -> Response<Vec<u8>> {
        let (status, body) = match self.stream_script(path.trim_start_matches('/')) {
            Ok(script) => (StatusCode::OK, script),
            Err(e) => {
                tracing::warn!(error = %e, "no script for the page");
                (StatusCode::NOT_FOUND, String::new())
            }
        };
        let mut response = Response::new(body.into_bytes());
        *response.status_mut() = status;
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/javascript; charset=utf-8"),
        );
        // A plugin installed again may have another script.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }

    pub async fn stream_fetch(
        &self,
        id: &str,
        url: &str,
        headers: &[(String, String)],
    ) -> CommandResult<FetchedPage> {
        let plugin = self.stream_plugin(id)?;
        plugin.fetch_page(url, headers).await.map_err(plugin_error)
    }

    /// Download a subtitle file a stream plugin found, under its permissions.
    pub async fn stream_subtitle(
        &self,
        id: &str,
        url: &str,
    ) -> CommandResult<kinora_plugins::FetchedPage> {
        let plugin = self.stream_plugin(id)?;
        let page = plugin.fetch_page(url, &[]).await.map_err(plugin_error)?;
        if page.status < 200 || page.status >= 300 {
            return Err(CommandError::Invalid(format!(
                "the subtitle server answered {}",
                page.status
            )));
        }
        Ok(page)
    }

    pub async fn remove(&self, state: &AppState, id: &str) -> CommandResult<()> {
        let folder = Self::folder(state, id)?;
        if state.db.plugin(id).await?.is_none() {
            return Err(CommandError::NotFound(format!("plugin {id}")));
        }
        lock(&self.loaded).remove(id);
        lock(&self.errors).remove(id);
        lock(&self.offered).retain(|(p, _), _| p != id);
        state.db.remove_plugin(id).await?;
        if folder.exists() {
            std::fs::remove_dir_all(&folder).map_err(io)?;
        }
        tracing::info!(plugin = %id, "plugin removed");
        Ok(())
    }

    /// Ask the plugin that offered an item's match for it again, by the
    /// item's current title and year. `Ok(Err(reason))` when the plugin is
    /// not running or no longer offers the same id; the match is then left
    /// as it is.
    pub async fn refresh(
        &self,
        t: &kinora_db::MatchTarget,
        provider: &str,
        id: &str,
    ) -> CommandResult<Result<(Details, Option<PluginPoster>), String>> {
        let Some(plugin) = provider.strip_prefix(PROVIDER_PREFIX) else {
            return Err(CommandError::Invalid(format!("{provider} is not a plugin")));
        };
        let Some(kind) = LookupKind::from_item_kind(&t.kind) else {
            return Ok(Err(format!("{} items are not matched", t.kind)));
        };
        if !lock(&self.loaded).contains_key(plugin) {
            return Ok(Err(format!("the plugin {plugin} is not running")));
        }
        let found = self.search_in(Some(plugin), kind, &t.title, t.year).await;
        if !found.iter().any(|c| c.provider == provider && c.id == id) {
            return Ok(Err(format!(
                "the plugin {plugin} no longer offers this match"
            )));
        }
        self.details(provider, id).map(Ok)
    }

    /// Ask every running subtitle plugin. A plugin that fails or is slow
    /// is logged and left out; the error of the last failing one is kept
    /// for when nothing at all was found.
    pub async fn search_subtitles(
        &self,
        query: &SubtitleQuery,
    ) -> CommandResult<Vec<PluginSubtitle>> {
        let plugins: Vec<Arc<LoadedPlugin>> = lock(&self.loaded)
            .values()
            .filter(|p| p.manifest().kind == PluginKind::SubtitleProvider)
            .cloned()
            .collect();
        if plugins.is_empty() {
            return Err(CommandError::Invalid(
                "no subtitle plugin is installed and turned on".into(),
            ));
        }
        let mut out = Vec::new();
        let mut failed = None;
        for plugin in plugins {
            let id = plugin.manifest().id.clone();
            let found =
                match tokio::time::timeout(SEARCH_TIMEOUT, plugin.search_subtitles(query.clone()))
                    .await
                {
                    Ok(Ok(found)) => found,
                    Ok(Err(e)) => {
                        tracing::warn!(plugin = %id, error = %e, "subtitle search failed");
                        failed = Some(format!("{}: {e}", plugin.manifest().name));
                        continue;
                    }
                    Err(_) => {
                        tracing::warn!(plugin = %id, "subtitle search timed out");
                        failed = Some(format!("{}: no answer in time", plugin.manifest().name));
                        continue;
                    }
                };
            let mut offered = lock(&self.offered_subtitles);
            if offered.len() > 2000 {
                offered.clear();
            }
            for s in found {
                offered.insert((id.clone(), s.id.clone()), s.clone());
                out.push(PluginSubtitle {
                    plugin: id.clone(),
                    plugin_name: plugin.manifest().name.clone(),
                    subtitle: s,
                });
            }
        }
        match failed {
            Some(e) if out.is_empty() => Err(CommandError::Invalid(e)),
            _ => Ok(out),
        }
    }

    /// Ask every running item action plugin what it offers for an item.
    /// A plugin that fails or is slow is logged and left out.
    pub async fn item_actions(&self, item_id: i64, item: &ActionItem) -> Vec<PluginAction> {
        let plugins: Vec<Arc<LoadedPlugin>> = lock(&self.loaded)
            .values()
            .filter(|p| p.manifest().kind == PluginKind::ItemActions)
            .cloned()
            .collect();
        let mut out = Vec::new();
        for plugin in plugins {
            let id = plugin.manifest().id.clone();
            let found =
                match tokio::time::timeout(ACTION_TIMEOUT, plugin.item_actions(item.clone())).await
                {
                    Ok(Ok(found)) => found,
                    Ok(Err(e)) => {
                        tracing::warn!(plugin = %id, error = %e, "item actions failed");
                        continue;
                    }
                    Err(_) => {
                        tracing::warn!(plugin = %id, "item actions timed out");
                        continue;
                    }
                };
            let mut offered = lock(&self.offered_actions);
            if offered.len() > 2000 {
                offered.clear();
            }
            for action in found {
                offered.insert((id.clone(), action.id.clone(), item_id));
                out.push(PluginAction {
                    plugin: id.clone(),
                    plugin_name: plugin.manifest().name.clone(),
                    action,
                });
            }
        }
        out
    }

    /// Carry out an action a plugin offered for this item. A link it
    /// returns is remembered, so that only it can be opened afterwards.
    pub async fn run_item_action(
        &self,
        plugin: &str,
        id: &str,
        item_id: i64,
        item: ActionItem,
    ) -> CommandResult<ActionOutcome> {
        if !lock(&self.offered_actions).contains(&(plugin.to_string(), id.to_string(), item_id)) {
            return Err(CommandError::Invalid(
                "that action was not offered for this item".into(),
            ));
        }
        let loaded = lock(&self.loaded)
            .get(plugin)
            .cloned()
            .ok_or_else(|| CommandError::Invalid(format!("the plugin {plugin} is not running")))?;
        let outcome = tokio::time::timeout(ACTION_TIMEOUT, loaded.run_action(id.to_string(), item))
            .await
            .map_err(|_| CommandError::Invalid("the plugin did not answer in time".into()))?
            .map_err(plugin_error)?;
        if let ActionOutcome::OpenUrl(url) = &outcome {
            let mut links = lock(&self.offered_links);
            if links.len() > 200 {
                links.clear();
            }
            links.insert(url.clone());
        }
        Ok(outcome)
    }

    /// Open a link an action returned, once the user agreed, in the
    /// system's browser. Any other address is refused.
    pub fn open_link(&self, url: &str) -> CommandResult<()> {
        if !lock(&self.offered_links).remove(url) {
            return Err(CommandError::Invalid(
                "that link did not come from a plugin action".into(),
            ));
        }
        // Checked again: the set only ever holds checked links.
        let url = kinora_plugins::check_link(url).map_err(CommandError::Invalid)?;
        crate::device::open_in_browser(&url)
            .map_err(|e| CommandError::Invalid(format!("the browser could not be opened: {e}")))
    }

    /// Download a subtitle a plugin offered in a recent search and save it
    /// in the subtitle cache. Returns the file's path.
    pub async fn fetch_subtitle(
        &self,
        state: &AppState,
        plugin: &str,
        id: &str,
    ) -> CommandResult<PathBuf> {
        let offered = lock(&self.offered_subtitles)
            .get(&(plugin.to_string(), id.to_string()))
            .cloned()
            .ok_or_else(|| {
                CommandError::Invalid("that subtitle was not offered by a recent search".into())
            })?;
        let loaded = lock(&self.loaded)
            .get(plugin)
            .cloned()
            .ok_or_else(|| CommandError::Invalid(format!("the plugin {plugin} is not running")))?;
        let text = tokio::time::timeout(
            SEARCH_TIMEOUT,
            loaded.download_subtitle(offered.id.clone(), offered.format),
        )
        .await
        .map_err(|_| CommandError::Invalid("the plugin did not answer in time".into()))?
        .map_err(plugin_error)?;
        let dir = state.paths.subtitle_cache();
        tokio::fs::create_dir_all(&dir).await.map_err(io)?;
        // The name holds only the (checked) plugin id, a hash of the
        // plugin's own id, the language letters and a known extension.
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        offered.id.hash(&mut h);
        let language = if offered.language.is_empty() {
            "und"
        } else {
            &offered.language
        };
        let path = dir.join(format!(
            "{plugin}-{:016x}.{language}.{}",
            h.finish(),
            offered.format.extension()
        ));
        tokio::fs::write(&path, text).await.map_err(io)?;
        Ok(path)
    }

    /// Ask every running metadata plugin. A plugin that fails or is slow
    /// is logged and left out.
    pub async fn search(&self, kind: LookupKind, title: &str, year: Option<i64>) -> Vec<Candidate> {
        self.search_in(None, kind, title, year).await
    }

    async fn search_in(
        &self,
        only: Option<&str>,
        kind: LookupKind,
        title: &str,
        year: Option<i64>,
    ) -> Vec<Candidate> {
        let media = match kind {
            LookupKind::Movie => MediaKind::Movie,
            LookupKind::Show => MediaKind::Show,
            LookupKind::Album => MediaKind::Album,
            LookupKind::Artist => return Vec::new(),
        };
        let plugins: Vec<Arc<LoadedPlugin>> = lock(&self.loaded)
            .values()
            .filter(|p| p.manifest().kind == PluginKind::MetadataProvider)
            .filter(|p| only.is_none_or(|id| p.manifest().id == id))
            .cloned()
            .collect();
        let query = SearchQuery {
            kind: media,
            title: title.to_string(),
            year: year.and_then(|y| u32::try_from(y).ok()),
        };
        let mut out = Vec::new();
        for plugin in plugins {
            let id = plugin.manifest().id.clone();
            let found =
                match tokio::time::timeout(SEARCH_TIMEOUT, plugin.search(query.clone())).await {
                    Ok(Ok(found)) => found,
                    Ok(Err(e)) => {
                        tracing::warn!(plugin = %id, error = %e, "plugin search failed");
                        continue;
                    }
                    Err(_) => {
                        tracing::warn!(plugin = %id, "plugin search timed out");
                        continue;
                    }
                };
            let mut offered = lock(&self.offered);
            if offered.len() > 2000 {
                offered.clear();
            }
            for c in found {
                offered.insert((id.clone(), c.id.clone()), c.clone());
                out.push(Candidate {
                    provider: format!("{PROVIDER_PREFIX}{id}"),
                    id: c.id,
                    kind,
                    title: c.title,
                    year: c.year.map(i64::from),
                    overview: c.overview,
                    image_url: c.poster_url,
                    subtitle: Some(plugin.manifest().name.clone()),
                    provider_score: None,
                    country: None,
                });
            }
        }
        out
    }

    /// The details to apply for a candidate a plugin offered, and the
    /// plugin with its poster's URL. The poster is left out of the details:
    /// it must be fetched with [`LoadedPlugin::fetch_image`], under the
    /// plugin's own permissions, not by the metadata client.
    pub fn details(
        &self,
        provider: &str,
        id: &str,
    ) -> CommandResult<(Details, Option<PluginPoster>)> {
        let plugin = provider
            .strip_prefix(PROVIDER_PREFIX)
            .ok_or_else(|| CommandError::Invalid(format!("{provider} is not a plugin")))?;
        let c = lock(&self.offered)
            .get(&(plugin.to_string(), id.to_string()))
            .cloned()
            .ok_or_else(|| {
                CommandError::Invalid("search again: that result is no longer known".into())
            })?;
        let details = Details {
            provider: provider.to_string(),
            id: id.to_string(),
            meta: kinora_db::ItemMetadata {
                title: Some(c.title),
                year: c.year.map(i64::from),
                overview: c.overview,
                genres: (!c.genres.is_empty()).then_some(c.genres),
                external_ids: vec![(provider.to_string(), id.to_string())],
                ..Default::default()
            },
            poster_url: None,
            backdrop_url: None,
            children: Vec::new(),
        };
        let poster = c.poster_url.and_then(|url| {
            let loaded = lock(&self.loaded).get(plugin).cloned()?;
            loaded.may_fetch(&url).then_some((loaded, url))
        });
        Ok((details, poster))
    }
}

/// Copy a plugin's manifest and component (regular files of sensible size
/// only) from `source` into a fresh `staging` folder below `root`, and
/// return the copied manifest, read again from the copy.
fn stage(source: &Path, root: &Path, staging: &Path) -> CommandResult<Manifest> {
    let offered = Manifest::read(source).map_err(plugin_error)?;
    let copy = || -> Result<(), String> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(staging);
        std::fs::create_dir_all(staging).map_err(|e| e.to_string())?;
        for (name, max) in [
            (MANIFEST_FILE, MAX_MANIFEST_BYTES),
            (offered.component.as_str(), MAX_COMPONENT_BYTES),
        ] {
            let from = source.join(name);
            let meta = std::fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > max {
                return Err(format!(
                    "{name} must be a regular file of at most {max} bytes"
                ));
            }
            std::fs::copy(&from, staging.join(name)).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    copy().map_err(|e| CommandError::Invalid(format!("cannot copy the plugin: {e}")))?;
    let staged = Manifest::read(staging).map_err(plugin_error)?;
    if staged.component != offered.component {
        return Err(CommandError::Invalid(
            "the plugin changed while it was being copied".into(),
        ));
    }
    Ok(staged)
}

/// Automatic matching asks the running metadata plugins, as "Fix match"
/// does; the poster is fetched with the plugin's own permissions.
impl kinora_metadata::ExtraProviders for PluginService {
    fn search<'a>(
        &'a self,
        kind: LookupKind,
        title: &'a str,
        year: Option<i64>,
    ) -> kinora_metadata::BoxFuture<'a, Vec<Candidate>> {
        Box::pin(PluginService::search(self, kind, title, year))
    }

    fn details<'a>(
        &'a self,
        provider: &'a str,
        id: &'a str,
    ) -> kinora_metadata::BoxFuture<'a, Option<(Details, Option<kinora_metadata::FetchedImage>)>>
    {
        Box::pin(async move {
            let (details, poster) = PluginService::details(self, provider, id).ok()?;
            let image = match poster {
                Some((plugin, url)) => match plugin.fetch_image(&url).await {
                    Ok((bytes, _)) => Some((url, bytes)),
                    Err(e) => {
                        tracing::warn!(plugin = %provider, error = %e, "plugin poster not fetched");
                        None
                    }
                },
                None => None,
            };
            Some((details, image))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn state(dir: &Path) -> AppState {
        let paths = kinora_core::AppPaths::at(dir);
        paths.ensure().unwrap();
        AppState::initialise(paths).await.unwrap()
    }

    #[tokio::test]
    async fn the_plugin_that_comes_with_the_app_installs_and_runs() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path()).await;
        let service = PluginService::default();
        let offer = service.bundled(&state).await.unwrap();
        assert!(offer.installed.is_none() && !offer.newer);
        let id = offer.manifest.id.clone();

        let view = service.install_bundled(&state).await.unwrap();
        assert_eq!((view.status, &view.granted), ("running", &view.requested));
        assert_eq!(service.stream_plugins().len(), 1);
        let served = service.serve_script(&format!("/{id}"));
        assert_eq!(served.status(), StatusCode::OK);
        assert_eq!(
            served.headers()[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        let body = std::str::from_utf8(served.body()).unwrap();
        assert!(body.contains(BUNDLED_SCRIPT));
        assert!(body.contains(&format!("[\"{id}\"] = function (host)")));
        assert_eq!(
            service.serve_script("/org.example.other").status(),
            StatusCode::NOT_FOUND
        );
        let folders: Vec<_> = std::fs::read_dir(state.paths.plugins())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(folders, [id.as_str()], "nothing is left behind");

        // Turned off, it is offered as such; the button turns it on.
        service.set_enabled(&state, &id, false).await.unwrap();
        let offer = service.bundled(&state).await.unwrap();
        assert_eq!(offer.installed.unwrap().status, "disabled");
        assert_eq!(
            service.install_bundled(&state).await.unwrap().status,
            "running"
        );

        // It is there after a restart, also for a page that asks at once.
        let again = Arc::new(PluginService::default());
        let asked = tokio::spawn({
            let again = Arc::clone(&again);
            async move {
                again.started().await;
                again.stream_plugins().len()
            }
        });
        tokio::task::yield_now().await;
        again.load_installed(&state).await;
        assert_eq!(asked.await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_newer_one_is_kept_and_an_older_one_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(&dir.path().join("data")).await;
        let service = PluginService::default();
        let bundled = service.bundled(&state).await.unwrap().manifest;
        let source = dir.path().join("other");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join(&bundled.component), "var other = 1;").unwrap();
        for (version, newer, after) in [
            ("999.0.0", false, "999.0.0"),
            ("0.0.1", true, bundled.version.as_str()),
        ] {
            let text = BUNDLED_MANIFEST.replace(
                &format!("version = \"{}\"", bundled.version),
                &format!("version = \"{version}\""),
            );
            std::fs::write(source.join(MANIFEST_FILE), text).unwrap();
            // Without the permission it asks for, as when its box is not ticked.
            service
                .install(&state, &source.to_string_lossy(), &bundled.id, vec![])
                .await
                .unwrap();
            assert_eq!(service.bundled(&state).await.unwrap().newer, newer);
            let view = service.install_bundled(&state).await.unwrap();
            assert_eq!(view.version, after);
            assert_eq!(view.granted, view.requested);
        }
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.1", "1"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(!is_newer("0.1.0", "0.1.0-beta"));
        assert!(!is_newer("0.1.0", "0.2.0"));
    }
}
