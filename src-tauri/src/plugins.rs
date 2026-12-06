//! Installed plugins: installing with the permissions the user ticked,
//! loading them at start, and asking metadata plugins during "Fix match".
//!
//! A plugin is installed by copying its manifest and component (nothing
//! else) into `plugins/<id>/` below the data folder. It is compiled and
//! checked before it is recorded, so a broken plugin is never installed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kinora_metadata::{Candidate, Details, LookupKind};
use kinora_plugins::{
    Limits, LoadedPlugin, MANIFEST_FILE, Manifest, MediaKind, Permission, PluginHost, PluginKind,
    SearchQuery,
};
use serde::Serialize;

use crate::{AppState, CommandError, CommandResult};

/// How long "Fix match" waits for one plugin.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);
/// Prefix of the provider name plugin candidates carry.
pub const PROVIDER_PREFIX: &str = "plugin:";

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

#[derive(Default)]
pub struct PluginService {
    host: OnceLock<PluginHost>,
    loaded: Mutex<HashMap<String, Arc<LoadedPlugin>>>,
    errors: Mutex<HashMap<String, String>>,
    /// The candidates plugins offered in recent searches, by (plugin,
    /// candidate id), so the one the user picks can be applied.
    offered: Mutex<HashMap<(String, String), kinora_plugins::Candidate>>,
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
        // Ids come from checked manifests; refuse anything path-like anyway.
        if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
            return Err(CommandError::Invalid(format!("bad plugin id {id:?}")));
        }
        Ok(state.paths.plugins().join(id))
    }

    /// Load every enabled plugin. Failures are kept for the plugin list.
    pub async fn load_installed(&self, state: &AppState) {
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
        let manifest = Manifest::read(Path::new(path)).map_err(plugin_error)?;
        let installed_version = state.db.plugin(&manifest.id).await?.map(|p| p.version);
        Ok(PluginOffer {
            path: path.to_string(),
            requested: manifest
                .requested()
                .iter()
                .map(ToString::to_string)
                .collect(),
            manifest,
            installed_version,
        })
    }

    /// Install (or update) the plugin in `path` with exactly `granted`.
    pub async fn install(
        &self,
        state: &AppState,
        path: &str,
        granted: Vec<String>,
    ) -> CommandResult<PluginView> {
        let source = Path::new(path);
        let manifest = Manifest::read(source).map_err(plugin_error)?;
        let id = manifest.id.clone();
        let target = Self::folder(state, &id)?;
        let root = state.paths.plugins();
        std::fs::create_dir_all(&root).map_err(io)?;
        let staging = root.join(format!(".{id}.new"));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(io)?;
        let copied = (|| -> std::io::Result<()> {
            std::fs::copy(source.join(MANIFEST_FILE), staging.join(MANIFEST_FILE))?;
            std::fs::copy(
                source.join(&manifest.component),
                staging.join(&manifest.component),
            )?;
            Ok(())
        })();
        if let Err(e) = copied {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(CommandError::Invalid(format!(
                "cannot copy the plugin: {e}"
            )));
        }
        // Compile and check the copy before anything is recorded.
        let plugin = match self.load_dir(&staging, &granted).await {
            Ok(p) => p,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(e);
            }
        };
        lock(&self.loaded).remove(&id);
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(io)?;
        }
        std::fs::rename(&staging, &target).map_err(io)?;
        let json =
            serde_json::to_value(&manifest).map_err(|e| CommandError::Invalid(e.to_string()))?;
        state
            .db
            .save_plugin(&id, &manifest.version, &json, &granted)
            .await?;
        lock(&self.errors).remove(&id);
        lock(&self.loaded).insert(id.clone(), plugin);
        tracing::info!(plugin = %id, ?granted, "plugin installed");
        self.view(state, &id).await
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
            requested: m
                .map(|m| m.requested().iter().map(ToString::to_string).collect())
                .unwrap_or_default(),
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

    pub async fn remove(&self, state: &AppState, id: &str) -> CommandResult<()> {
        let folder = Self::folder(state, id)?;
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

    /// Ask every running metadata plugin. A plugin that fails or is slow
    /// is logged and left out.
    pub async fn search(&self, kind: LookupKind, title: &str, year: Option<i64>) -> Vec<Candidate> {
        let media = match kind {
            LookupKind::Movie => MediaKind::Movie,
            LookupKind::Show => MediaKind::Show,
            LookupKind::Album => MediaKind::Album,
            LookupKind::Artist => return Vec::new(),
        };
        let plugins: Vec<Arc<LoadedPlugin>> = lock(&self.loaded)
            .values()
            .filter(|p| p.manifest().kind == PluginKind::MetadataProvider)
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
                });
            }
        }
        out
    }

    /// The details to apply for a candidate a plugin offered.
    pub fn details(&self, provider: &str, id: &str) -> CommandResult<Details> {
        let plugin = provider
            .strip_prefix(PROVIDER_PREFIX)
            .ok_or_else(|| CommandError::Invalid(format!("{provider} is not a plugin")))?;
        let c = lock(&self.offered)
            .get(&(plugin.to_string(), id.to_string()))
            .cloned()
            .ok_or_else(|| {
                CommandError::Invalid("search again: that result is no longer known".into())
            })?;
        Ok(Details {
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
            poster_url: c.poster_url,
            backdrop_url: None,
            children: Vec::new(),
        })
    }
}
