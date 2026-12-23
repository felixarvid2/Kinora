//! Compiling plugins and calling them in a sandbox.

use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};

use crate::manifest::{Manifest, Permission, PluginKind};
use crate::{PluginError, Result};

mod metadata_world {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "metadata-provider",
        // Host functions can end the call, so a plugin that keeps calling
        // them (logging in a loop, asking for refused URLs) is stopped
        // instead of running outside the fuel meter.
        imports: { default: trappable },
    });
}

mod subtitle_world {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "subtitle-provider",
        imports: { default: trappable },
        // The same `host` interface as metadata plugins, linked once.
        with: { "kinora:plugin/host": super::metadata_world::kinora::plugin::host },
    });
}

mod action_world {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "item-actions",
        imports: { default: trappable },
        with: { "kinora:plugin/host": super::metadata_world::kinora::plugin::host },
    });
}

use action_world::ItemActions;
use action_world::exports::kinora::plugin::actions::{
    Action as WitAction, Item as WitItem, Outcome as WitOutcome,
};
use metadata_world::MetadataProvider;
use metadata_world::kinora;
use metadata_world::kinora::plugin::host::{Level, Response};
use metadata_world::kinora::plugin::types::Candidate as WitCandidate;
use metadata_world::kinora::plugin::types::{MediaKind as WitKind, SearchQuery as WitQuery};
use subtitle_world::SubtitleProvider;
use subtitle_world::exports::kinora::plugin::subtitles::{
    Subtitle as WitSubtitle, SubtitleQuery as WitSubtitleQuery,
};

const MAX_CANDIDATES: usize = 50;
const MAX_SUBTITLES: usize = 100;
const MAX_ACTIONS: usize = 10;
const MAX_FETCH_BYTES: usize = 4 << 20;
const MAX_REDIRECTS: usize = 5;
/// The largest subtitle file Kinora accepts from a plugin.
pub const MAX_SUBTITLE_BYTES: usize = 4 << 20;
/// The largest component Kinora compiles.
pub const MAX_COMPONENT_BYTES: u64 = 32 << 20;
/// How often the engine's epoch advances; call time is counted in these.
const TICK: Duration = Duration::from_millis(100);
/// Most bytes a plugin can hand the host in one call (a URL, a log line).
const HOSTCALL_BYTES: usize = 1 << 20;
const MAX_LOG_CALLS: u32 = 500;
const MAX_LOG_BYTES: usize = 256 << 10;

/// What a plugin may use in one call.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Wasm instructions, roughly; a call that uses them up ends.
    pub fuel: u64,
    /// Linear memory, in bytes.
    pub memory_bytes: usize,
    /// HTTP requests per call.
    pub requests: u32,
    /// Bytes of one response body.
    pub body_bytes: usize,
    /// One request's timeout.
    pub request_timeout: Duration,
    /// Wall-clock time for one call. The plugin's own code is interrupted
    /// when it runs out; a request in flight ends at its own timeout.
    pub call_time: Duration,
    /// Bytes of one image a plugin points at.
    pub image_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            fuel: 2_000_000_000,
            memory_bytes: 64 << 20,
            requests: 20,
            body_bytes: 4 << 20,
            request_timeout: Duration::from_secs(15),
            call_time: Duration::from_secs(30),
            image_bytes: 20 << 20,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Movie,
    Show,
    Album,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchQuery {
    pub kind: MediaKind,
    pub title: String,
    pub year: Option<u32>,
}

/// A possible match from a plugin, cut to sensible sizes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub year: Option<u32>,
    pub overview: Option<String>,
    /// Kept only when it is on a host granted to the plugin.
    pub poster_url: Option<String>,
    pub genres: Vec<String>,
}

/// What is playing, for a subtitle search.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleQuery {
    pub title: String,
    pub year: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub languages: Vec<String>,
    pub file_name: Option<String>,
}

/// The formats Kinora loads from subtitle plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
}

impl SubtitleFormat {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "srt" | "subrip" => Some(Self::Srt),
            "vtt" | "webvtt" => Some(Self::Vtt),
            "ass" | "ssa" => Some(Self::Ass),
            _ => None,
        }
    }

    /// The file extension to save it with.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Ass => "ass",
        }
    }
}

/// A subtitle a plugin found, cut to sensible sizes. Results in a format
/// Kinora does not load are dropped.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleResult {
    pub id: String,
    pub language: String,
    pub name: String,
    pub format: SubtitleFormat,
    pub hearing_impaired: bool,
}

/// The item an item action plugin is asked about.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionItem {
    pub kind: String,
    pub title: String,
    pub year: Option<u32>,
    pub parent_title: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// (source, id) pairs, e.g. ("imdb", "tt0113277").
    pub external_ids: Vec<(String, String)>,
}

impl ActionItem {
    fn to_wit(&self) -> WitItem {
        WitItem {
            kind: self.kind.clone(),
            title: self.title.clone(),
            year: self.year,
            parent_title: self.parent_title.clone(),
            season: self.season,
            episode: self.episode,
            external_ids: self.external_ids.clone(),
        }
    }
}

/// One action a plugin offers for an item.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ItemAction {
    pub id: String,
    pub label: String,
}

/// What an action came to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum ActionOutcome {
    /// Show this to the user.
    Message(String),
    /// Open this page in the browser once the user agrees (already checked
    /// by [`check_link`]).
    OpenUrl(String),
}

/// A page fetched for a stream plugin.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedPage {
    pub status: u16,
    pub url: String,
    pub content_type: Option<String>,
    pub body: String,
}

/// Compiles plugins. One per process is enough; it is cheap to clone.
#[derive(Clone)]
pub struct PluginHost {
    engine: Engine,
    linker: Arc<Linker<State>>,
    client: reqwest::Client,
    limits: Limits,
}

impl PluginHost {
    pub fn new(limits: Limits) -> Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.consume_fuel(true);
        config.epoch_interruption(true);
        let engine = Engine::new(&config).map_err(|e| PluginError::Load(e.to_string()))?;
        // Advance the epoch while the engine lives, so a call that spends
        // its wall-clock time is interrupted even where fuel lasts.
        let weak = engine.weak();
        std::thread::Builder::new()
            .name("plugin-epoch".into())
            .spawn(move || {
                while let Some(engine) = weak.upgrade() {
                    engine.increment_epoch();
                    drop(engine);
                    std::thread::sleep(TICK);
                }
            })
            .map_err(|e| PluginError::Load(e.to_string()))?;
        let mut linker = Linker::new(&engine);
        // Kinora's host interface and nothing else: a component that
        // imports WASI or anything unknown fails to instantiate.
        MetadataProvider::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .map_err(|e| PluginError::Load(e.to_string()))?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            // Names resolve to public addresses only (see `PublicOnly`), and
            // nothing goes through a proxy, which would resolve them itself.
            .dns_resolver(Arc::new(PublicOnly))
            .no_proxy()
            .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION"), " (plugin)"))
            .timeout(limits.request_timeout)
            .build()
            .map_err(|e| PluginError::Load(e.to_string()))?;
        Ok(Self {
            engine,
            linker: Arc::new(linker),
            client,
            limits,
        })
    }

    /// Read `dir`'s manifest, check `granted` against what it asks for and
    /// compile its component. Nothing of the plugin runs yet.
    pub fn load(&self, dir: &Path, granted: &[Permission]) -> Result<LoadedPlugin> {
        let manifest = Manifest::read(dir)?;
        let requested = manifest.requested();
        if let Some(extra) = granted.iter().find(|p| !requested.contains(p)) {
            return Err(PluginError::Permission(format!(
                "{} was granted but the plugin does not ask for it",
                extra
            )));
        }
        let path: PathBuf = dir.join(&manifest.component);
        let bytes = read_file(&path, MAX_COMPONENT_BYTES).map_err(PluginError::Load)?;
        let (component, script) = if manifest.kind == PluginKind::StreamProvider {
            let script = String::from_utf8(bytes)
                .map_err(|_| PluginError::Load("the stream plugin script is not UTF-8".into()))?;
            (None, Some(script))
        } else {
            let component = Component::new(&self.engine, &bytes)
                .map_err(|e| PluginError::Load(format!("{e:#}")))?;
            (Some(component), None)
        };
        let plugin = LoadedPlugin {
            host: self.clone(),
            hosts: granted
                .iter()
                .map(|p| match p {
                    Permission::Network(h) => h.clone(),
                })
                .collect(),
            manifest,
            component,
            script,
        };
        // Fail now, not at the first search, when it targets another world
        // or imports what Kinora does not offer.
        if plugin.component.is_some() {
            plugin.instantiate()?;
        }
        Ok(plugin)
    }
}

/// A compiled plugin and the permissions it was given.
pub struct LoadedPlugin {
    host: PluginHost,
    manifest: Manifest,
    component: Option<Component>,
    script: Option<String>,
    hosts: Vec<String>,
}

impl std::fmt::Debug for LoadedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedPlugin")
            .field("id", &self.manifest.id)
            .field("hosts", &self.hosts)
            .finish()
    }
}

impl LoadedPlugin {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// A fresh store with this call's limits.
    fn store(&self) -> Result<Store<State>> {
        let limits = &self.host.limits;
        let state = State {
            plugin: self.manifest.id.clone(),
            hosts: self.hosts.clone(),
            client: self.host.client.clone(),
            runtime: tokio::runtime::Handle::try_current().ok(),
            requests_left: limits.requests,
            log_calls_left: MAX_LOG_CALLS,
            log_bytes_left: MAX_LOG_BYTES,
            body_bytes: limits.body_bytes,
            deadline: Instant::now() + limits.call_time,
            // One linear memory, so `memory_bytes` is the whole budget.
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes)
                .instances(16)
                .tables(8)
                .memories(1)
                .table_elements(100_000)
                .build(),
        };
        let mut store = Store::new(&self.host.engine, state);
        store.limiter(|s| &mut s.limits);
        store
            .set_fuel(limits.fuel)
            .map_err(|e| PluginError::Load(e.to_string()))?;
        // Copying a response body into the plugin counts against this too,
        // so it must cover the largest body `http-get` hands over.
        store.set_hostcall_fuel(HOSTCALL_BYTES + 2 * limits.body_bytes);
        store.set_epoch_deadline(limits.call_time.as_millis().div_ceil(TICK.as_millis()) as u64);
        store.epoch_deadline_trap();
        Ok(store)
    }

    /// Instantiate the component for the world its manifest names; fails
    /// when it targets another world or imports what Kinora does not offer.
    /// The JavaScript source of a stream-provider plugin.
    pub fn script(&self) -> Option<&str> {
        self.script.as_deref()
    }

    fn wasm(&self) -> Result<&Component> {
        self.component
            .as_ref()
            .ok_or_else(|| PluginError::Plugin("this plugin has no WebAssembly component".into()))
    }

    fn instantiate(&self) -> Result<()> {
        let mut store = self.store()?;
        let component = self.wasm()?;
        let linked = match self.manifest.kind {
            PluginKind::MetadataProvider => {
                MetadataProvider::instantiate(&mut store, component, &self.host.linker).map(drop)
            }
            PluginKind::SubtitleProvider => {
                SubtitleProvider::instantiate(&mut store, component, &self.host.linker).map(drop)
            }
            PluginKind::ItemActions => {
                ItemActions::instantiate(&mut store, component, &self.host.linker).map(drop)
            }
            PluginKind::StreamProvider => {
                return Err(PluginError::Plugin(
                    "stream plugins have no WebAssembly component".into(),
                ));
            }
        };
        linked.map_err(|e| call_error(&e))
    }

    fn metadata(&self) -> Result<(Store<State>, MetadataProvider)> {
        if self.manifest.kind != PluginKind::MetadataProvider {
            return Err(PluginError::Plugin("this is not a metadata plugin".into()));
        }
        let mut store = self.store()?;
        let bindings = MetadataProvider::instantiate(&mut store, self.wasm()?, &self.host.linker)
            .map_err(|e| call_error(&e))?;
        Ok((store, bindings))
    }

    fn subtitles(&self) -> Result<(Store<State>, SubtitleProvider)> {
        if self.manifest.kind != PluginKind::SubtitleProvider {
            return Err(PluginError::Plugin("this is not a subtitle plugin".into()));
        }
        let mut store = self.store()?;
        let bindings = SubtitleProvider::instantiate(&mut store, self.wasm()?, &self.host.linker)
            .map_err(|e| call_error(&e))?;
        Ok((store, bindings))
    }

    fn actions(&self) -> Result<(Store<State>, ItemActions)> {
        if self.manifest.kind != PluginKind::ItemActions {
            return Err(PluginError::Plugin(
                "this is not an item action plugin".into(),
            ));
        }
        let mut store = self.store()?;
        let bindings = ItemActions::instantiate(&mut store, self.wasm()?, &self.host.linker)
            .map_err(|e| call_error(&e))?;
        Ok((store, bindings))
    }

    /// The actions an item action plugin offers for `item`: at most
    /// [`MAX_ACTIONS`], with short labels.
    pub async fn item_actions(self: &Arc<Self>, item: ActionItem) -> Result<Vec<ItemAction>> {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let (mut store, bindings) = this.actions()?;
            let found = bindings
                .kinora_plugin_actions()
                .call_actions(&mut store, &item.to_wit())
                .map_err(|e| call_error(&e))?;
            Ok(found
                .into_iter()
                .filter_map(tidy_action)
                .take(MAX_ACTIONS)
                .collect())
        })
        .await
        .map_err(|e| PluginError::Trap(e.to_string()))?
    }

    /// Carry out an action. A message is cut to a reasonable length; a link
    /// must be a plain http(s) URL (no user name or password in it), else
    /// the call fails.
    pub async fn run_action(
        self: &Arc<Self>,
        id: String,
        item: ActionItem,
    ) -> Result<ActionOutcome> {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let (mut store, bindings) = this.actions()?;
            let outcome = bindings
                .kinora_plugin_actions()
                .call_run(&mut store, &clip(&id, 200), &item.to_wit())
                .map_err(|e| call_error(&e))?
                .map_err(|m| PluginError::Plugin(clip(&m, 500)))?;
            match outcome {
                WitOutcome::Message(m) => Ok(ActionOutcome::Message(clip(m.trim(), 2000))),
                WitOutcome::OpenUrl(u) => check_link(&u)
                    .map(ActionOutcome::OpenUrl)
                    .map_err(PluginError::Plugin),
            }
        })
        .await
        .map_err(|e| PluginError::Trap(e.to_string()))?
    }

    /// Ask a subtitle plugin for subtitles, in a fresh instance on a
    /// blocking thread.
    pub async fn search_subtitles(
        self: &Arc<Self>,
        query: SubtitleQuery,
    ) -> Result<Vec<SubtitleResult>> {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || this.search_subtitles_blocking(&query))
            .await
            .map_err(|e| PluginError::Trap(e.to_string()))?
    }

    fn search_subtitles_blocking(&self, query: &SubtitleQuery) -> Result<Vec<SubtitleResult>> {
        let (mut store, bindings) = self.subtitles()?;
        let wit = WitSubtitleQuery {
            title: query.title.clone(),
            year: query.year,
            season: query.season,
            episode: query.episode,
            languages: query.languages.clone(),
            file_name: query.file_name.clone(),
        };
        let found = bindings
            .kinora_plugin_subtitles()
            .call_search(&mut store, &wit)
            .map_err(|e| call_error(&e))?
            .map_err(|m| PluginError::Plugin(clip(&m, 500)))?;
        Ok(found
            .into_iter()
            .filter_map(tidy_subtitle)
            .take(MAX_SUBTITLES)
            .collect())
    }

    /// Download a subtitle the plugin offered and check it: at most
    /// [`MAX_SUBTITLE_BYTES`], text that looks like `format`. Returns UTF-8
    /// text (Windows-1252 is converted, as older subtitle files often are).
    pub async fn download_subtitle(
        self: &Arc<Self>,
        id: String,
        format: SubtitleFormat,
    ) -> Result<String> {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let (mut store, bindings) = this.subtitles()?;
            let bytes = bindings
                .kinora_plugin_subtitles()
                .call_download(&mut store, &clip(&id, 200))
                .map_err(|e| call_error(&e))?
                .map_err(|m| PluginError::Plugin(clip(&m, 500)))?;
            check_subtitle(&bytes, format).map_err(PluginError::Plugin)
        })
        .await
        .map_err(|e| PluginError::Trap(e.to_string()))?
    }

    /// Ask a metadata plugin for matches. Runs on a blocking thread; each
    /// call gets a fresh instance, so no state survives between calls.
    pub async fn search(self: &Arc<Self>, query: SearchQuery) -> Result<Vec<Candidate>> {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || this.search_blocking(&query))
            .await
            .map_err(|e| PluginError::Trap(e.to_string()))?
    }

    fn search_blocking(&self, query: &SearchQuery) -> Result<Vec<Candidate>> {
        let (mut store, bindings) = self.metadata()?;
        let wit = WitQuery {
            kind: match query.kind {
                MediaKind::Movie => WitKind::Movie,
                MediaKind::Show => WitKind::Show,
                MediaKind::Album => WitKind::Album,
            },
            title: query.title.clone(),
            year: query.year,
        };
        let found = bindings
            .kinora_plugin_metadata()
            .call_search(&mut store, &wit)
            .map_err(|e| call_error(&e))?
            .map_err(|m| PluginError::Plugin(clip(&m, 500)))?;
        Ok(found
            .into_iter()
            .take(MAX_CANDIDATES)
            .map(|c| self.tidy(c))
            .collect())
    }

    /// Fetch a page for a stream plugin: follows up to five redirects,
    /// checks the grant for every hop, allows a small set of request headers
    /// and returns at most [`MAX_FETCH_BYTES`] of text.
    pub async fn fetch_page(&self, url: &str, headers: &[(String, String)]) -> Result<FetchedPage> {
        let mut current =
            url::Url::parse(url).map_err(|e| PluginError::Permission(format!("not a URL: {e}")))?;
        let allowed = [
            "accept",
            "accept-language",
            "user-agent",
            "cookie",
            "referer",
            "origin",
        ];
        let mut clean_headers: Vec<(String, String)> = Vec::new();
        for (name, value) in headers {
            let lower = name.trim().to_ascii_lowercase();
            if !allowed.contains(&lower.as_str()) {
                continue;
            }
            if value.len() > 2048 || value.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
                return Err(PluginError::Permission(format!(
                    "invalid value for the {lower} header"
                )));
            }
            clean_headers.push((lower, value.clone()));
        }
        for _ in 0..=MAX_REDIRECTS {
            granted(&self.hosts, &current).map_err(PluginError::Permission)?;
            let mut req = self.host.client.get(current.clone());
            for (name, value) in &clean_headers {
                req = req.header(name.as_str(), value.as_str());
            }
            let mut response = req
                .send()
                .await
                .map_err(|e| PluginError::Plugin(format!("request failed: {e}")))?;
            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let Some(location) = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                else {
                    return Err(PluginError::Plugin("redirect without a location".into()));
                };
                current = current.join(location).map_err(|e| {
                    PluginError::Permission(format!("invalid redirect address: {e}"))
                })?;
                continue;
            }
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| clip(s, 200));
            let mut body = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|e| PluginError::Plugin(format!("reading the page failed: {e}")))?
            {
                if body.len() + chunk.len() > MAX_FETCH_BYTES {
                    return Err(PluginError::Plugin(format!(
                        "the page is larger than {MAX_FETCH_BYTES} bytes"
                    )));
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(FetchedPage {
                status,
                url: current.to_string(),
                content_type,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        Err(PluginError::Plugin("too many redirects".into()))
    }

    /// True when `url` is an http(s) URL on a host granted to this plugin.
    /// Kinora fetches nothing a plugin names (an image) unless this holds,
    /// so a plugin cannot reach other hosts through Kinora.
    pub fn may_fetch(&self, url: &str) -> bool {
        url::Url::parse(url).is_ok_and(|u| granted(&self.hosts, &u).is_ok())
    }

    /// Download an image a plugin pointed at, as the plugin itself would
    /// fetch: only from a granted host, no redirects, public addresses
    /// only and at most [`Limits::image_bytes`]. Returns the bytes and the
    /// content type.
    pub async fn fetch_image(&self, url: &str) -> Result<(Vec<u8>, Option<String>)> {
        let parsed = url::Url::parse(url).map_err(|e| PluginError::Permission(e.to_string()))?;
        granted(&self.hosts, &parsed).map_err(PluginError::Permission)?;
        let cap = self.host.limits.image_bytes;
        let fail = |m: String| PluginError::Plugin(m);
        let mut resp = self
            .host
            .client
            .get(parsed)
            .send()
            .await
            .map_err(|e| fail(format!("image request failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(fail(format!("the image server answered {}", resp.status())));
        }
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| clip(s, 200));
        if content_type
            .as_deref()
            .is_some_and(|t| !t.starts_with("image/"))
        {
            return Err(fail("the poster is not an image".into()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| fail(format!("reading the image failed: {e}")))?
        {
            if body.len() + chunk.len() > cap {
                return Err(fail(format!("the image is larger than {cap} bytes")));
            }
            body.extend_from_slice(&chunk);
        }
        Ok((body, content_type))
    }

    fn tidy(&self, c: WitCandidate) -> Candidate {
        Candidate {
            id: clip(&c.id, 200),
            title: clip(&c.title, 500),
            year: c.year.filter(|y| (1800..=3000).contains(y)),
            overview: c.overview.map(|o| clip(&o, 10_000)),
            poster_url: c
                .poster_url
                .filter(|u| u.len() <= 2000 && self.may_fetch(u)),
            genres: c.genres.iter().take(20).map(|g| clip(g, 100)).collect(),
        }
    }
}

fn tidy_action(a: WitAction) -> Option<ItemAction> {
    let label = clip(a.label.trim(), 80).replace('\n', " ");
    (!label.is_empty() && !a.id.is_empty()).then(|| ItemAction {
        id: clip(&a.id, 200),
        label,
    })
}

/// A link an action may open: http(s), at most 2000 characters, and no user
/// name or password (which can make an address look like another site's).
pub fn check_link(url: &str) -> std::result::Result<String, String> {
    if url.len() > 2000 {
        return Err("the plugin's link is too long".into());
    }
    let parsed =
        url::Url::parse(url.trim()).map_err(|e| format!("the plugin's link is not valid: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("the plugin's link is not a web page".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("the plugin's link has a user name in it".into());
    }
    Ok(parsed.to_string())
}

fn tidy_subtitle(s: WitSubtitle) -> Option<SubtitleResult> {
    let language: String = s
        .language
        .chars()
        .filter(|c| c.is_ascii_alphabetic() || *c == '-')
        .take(16)
        .collect();
    Some(SubtitleResult {
        id: clip(&s.id, 200),
        language: language.to_ascii_lowercase(),
        name: clip(&s.name, 300),
        format: SubtitleFormat::parse(&s.format)?,
        hearing_impaired: s.hearing_impaired,
    })
}

/// Check a subtitle file's size and that it looks like `format`; return
/// it as UTF-8 text without a byte-order mark.
pub fn check_subtitle(bytes: &[u8], format: SubtitleFormat) -> std::result::Result<String, String> {
    if bytes.is_empty() {
        return Err("the subtitle file is empty".into());
    }
    if bytes.len() > MAX_SUBTITLE_BYTES {
        return Err(format!(
            "the subtitle file is larger than {MAX_SUBTITLE_BYTES} bytes"
        ));
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        // Not UTF-8: read it as Windows-1252, where every byte is a character.
        Err(_) => bytes.iter().map(|&b| windows_1252(b)).collect(),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
    if text.contains('\0') {
        return Err("the subtitle file is not text".into());
    }
    let head = text.trim_start();
    let looks_right = match format {
        SubtitleFormat::Srt => text.contains("-->"),
        SubtitleFormat::Vtt => head.starts_with("WEBVTT"),
        SubtitleFormat::Ass => head.starts_with("[Script Info]"),
    };
    if !looks_right {
        return Err(format!("the file is not a {} subtitle", format.extension()));
    }
    Ok(text)
}

/// One Windows-1252 byte as a character: Latin-1, except 0x80–0x9F.
fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// The host ended a call because the plugin went past a limit.
#[derive(Debug)]
struct Stopped(String);

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Stopped {}

fn stop(message: &str) -> wasmtime::Error {
    wasmtime::Error::new(Stopped(message.to_string()))
}

fn call_error(e: &wasmtime::Error) -> PluginError {
    if let Some(Stopped(m)) = e.downcast_ref::<Stopped>() {
        return PluginError::Trap(m.clone());
    }
    match e.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => PluginError::OutOfFuel,
        Some(Trap::Interrupt) => PluginError::Trap("the call ran out of time".into()),
        Some(trap) => PluginError::Trap(trap.to_string()),
        None => PluginError::Trap(format!("{e:#}")),
    }
}

/// Read a regular file (not a link, device or pipe) of at most `max` bytes.
pub(crate) fn read_file(path: &Path, max: u64) -> std::result::Result<Vec<u8>, String> {
    let shown = path.display();
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    if meta.len() > max {
        return Err(format!("{shown} is larger than {max} bytes"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read {shown}: {e}"))?;
    if bytes.len() as u64 > max {
        return Err(format!("{shown} is larger than {max} bytes"));
    }
    Ok(bytes)
}

/// Resolves host names to public addresses only, so a granted name that
/// points at loopback or the local network does not reach it. Hosts given
/// as IP addresses are not resolved and so not filtered: granting one is
/// the user's explicit choice. `localhost` is allowed for the same reason.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let name = name.as_str().to_string();
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public = keep_public(&name, found);
            if public.is_empty() {
                return Err(format!("{name} does not resolve to a public address").into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn keep_public(name: &str, found: impl Iterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let local_ok = name == "localhost";
    found.filter(|a| local_ok || is_public(a.ip())).collect()
}

/// False for loopback, private, link-local, shared (CGNAT), unspecified,
/// broadcast, multicast and unique-local addresses, including IPv4
/// addresses wrapped in IPv6.
pub(crate) fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let s = v6.segments();
            // NAT64 (64:ff9b::/96) carries an IPv4 address too.
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let o = v6.octets();
                return is_public(IpAddr::V4([o[12], o[13], o[14], o[15]].into()));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}

fn clip(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max)
        .collect()
}

struct State {
    plugin: String,
    /// Granted `host` / `host:port` entries.
    hosts: Vec<String>,
    client: reqwest::Client,
    runtime: Option<tokio::runtime::Handle>,
    requests_left: u32,
    log_calls_left: u32,
    log_bytes_left: usize,
    body_bytes: usize,
    deadline: Instant,
    limits: StoreLimits,
}

/// Whether `url` falls under one of the granted `host` / `host:port`
/// entries.
fn granted(hosts: &[String], url: &url::Url) -> std::result::Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https URLs can be fetched".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs with credentials are not allowed".into());
    }
    let host = url.host_str().ok_or("the URL has no host")?;
    let key = match url.port() {
        // `url` leaves out the scheme's default port.
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    if hosts.iter().any(|h| h == "*") || hosts.contains(&key) {
        Ok(())
    } else {
        Err(format!("{key} was not granted to this plugin"))
    }
}

impl kinora::plugin::types::Host for State {}

impl kinora::plugin::host::Host for State {
    fn log(&mut self, level: Level, message: String) -> wasmtime::Result<()> {
        if self.log_calls_left == 0 || self.log_bytes_left < message.len() {
            return Err(stop("the plugin logged too much in one call"));
        }
        self.log_calls_left -= 1;
        self.log_bytes_left -= message.len();
        let message = clip(&message, 2000);
        let plugin = &self.plugin;
        match level {
            Level::Debug => tracing::debug!(plugin, "{message}"),
            Level::Info => tracing::info!(plugin, "{message}"),
            Level::Warn => tracing::warn!(plugin, "{message}"),
            Level::Error => tracing::error!(plugin, "{message}"),
        }
        Ok(())
    }

    fn http_get(&mut self, url: String) -> wasmtime::Result<std::result::Result<Response, String>> {
        // Every attempt counts, refused ones too, so asking again and
        // again for a forbidden URL ends the call rather than looping.
        if self.requests_left == 0 {
            return Err(stop("the plugin made too many requests in one call"));
        }
        if Instant::now() >= self.deadline {
            return Err(stop("the call ran out of time"));
        }
        self.requests_left -= 1;
        Ok(self.fetch(&url))
    }
}

impl State {
    fn fetch(&mut self, url: &str) -> std::result::Result<Response, String> {
        let parsed = url::Url::parse(url).map_err(|e| format!("not a URL: {e}"))?;
        if let Err(e) = granted(&self.hosts, &parsed) {
            tracing::warn!(plugin = %self.plugin, url = %parsed.origin().ascii_serialization(), "refused a request: {e}");
            return Err(e);
        }
        let runtime = self
            .runtime
            .clone()
            .ok_or("network requests need Kinora's runtime")?;
        let client = self.client.clone();
        let cap = self.body_bytes;
        runtime.block_on(async move {
            let mut resp = client
                .get(parsed)
                .send()
                .await
                .map_err(|e| format!("request failed: {e}"))?;
            let status = resp.status().as_u16();
            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| clip(s, 200));
            let mut body = Vec::new();
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| format!("reading the response failed: {e}"))?
            {
                if body.len() + chunk.len() > cap {
                    return Err(format!("the response is larger than {cap} bytes"));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(Response {
                status,
                content_type,
                body,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resolve_to_public_addresses_only() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.30",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.1.1",
            "64:ff9b::7f00:1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip} is not public");
        }
        for ip in [
            "93.184.215.14",
            "1.1.1.1",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip} is public");
        }
        let addrs = || {
            ["127.0.0.1:0", "192.168.1.2:0", "1.1.1.1:0"]
                .map(|a| a.parse::<SocketAddr>().unwrap())
                .into_iter()
        };
        assert_eq!(
            keep_public("intranet.example.org", addrs()),
            ["1.1.1.1:0".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(keep_public("localhost", addrs()).len(), 3);
    }

    #[test]
    fn only_small_regular_files_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        std::fs::write(&file, b"12345").unwrap();
        assert_eq!(read_file(&file, 5).unwrap(), b"12345");
        assert!(read_file(&file, 4).unwrap_err().contains("larger"));
        assert!(read_file(dir.path(), 100).is_err(), "a folder");
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert!(
                read_file(&link, 100)
                    .unwrap_err()
                    .contains("not a regular file")
            );
        }
    }
}
