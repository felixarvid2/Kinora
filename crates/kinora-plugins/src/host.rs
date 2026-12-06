//! Compiling plugins and calling them in a sandbox.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};

use crate::manifest::{Manifest, Permission, PluginKind};
use crate::{PluginError, Result};

wasmtime::component::bindgen!({
    path: "wit",
    world: "metadata-provider",
});

use kinora::plugin::host::{Level, Response};
use kinora::plugin::types::Candidate as WitCandidate;
use kinora::plugin::types::{MediaKind as WitKind, SearchQuery as WitQuery};

const MAX_CANDIDATES: usize = 50;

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
    /// After this, further requests in the same call are refused.
    pub call_time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            fuel: 2_000_000_000,
            memory_bytes: 64 << 20,
            requests: 20,
            body_bytes: 4 << 20,
            request_timeout: Duration::from_secs(15),
            call_time: Duration::from_secs(60),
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
        let engine = Engine::new(&config).map_err(|e| PluginError::Load(e.to_string()))?;
        let mut linker = Linker::new(&engine);
        // Kinora's host interface and nothing else: a component that
        // imports WASI or anything unknown fails to instantiate.
        MetadataProvider::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)
            .map_err(|e| PluginError::Load(e.to_string()))?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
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
        let bytes = std::fs::read(&path)
            .map_err(|e| PluginError::Load(format!("cannot read {}: {e}", path.display())))?;
        let component = Component::new(&self.engine, &bytes)
            .map_err(|e| PluginError::Load(format!("{e:#}")))?;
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
        };
        // Fail now, not at the first search, when it targets another world
        // or imports what Kinora does not offer.
        plugin.instantiate()?;
        Ok(plugin)
    }
}

/// A compiled plugin and the permissions it was given.
pub struct LoadedPlugin {
    host: PluginHost,
    manifest: Manifest,
    component: Component,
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

    fn instantiate(&self) -> Result<(Store<State>, MetadataProvider)> {
        let limits = &self.host.limits;
        let state = State {
            plugin: self.manifest.id.clone(),
            hosts: self.hosts.clone(),
            client: self.host.client.clone(),
            runtime: tokio::runtime::Handle::try_current().ok(),
            requests_left: limits.requests,
            body_bytes: limits.body_bytes,
            deadline: Instant::now() + limits.call_time,
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes)
                .instances(16)
                .tables(16)
                .memories(4)
                .table_elements(1 << 20)
                .build(),
        };
        let mut store = Store::new(&self.host.engine, state);
        store.limiter(|s| &mut s.limits);
        store
            .set_fuel(limits.fuel)
            .map_err(|e| PluginError::Load(e.to_string()))?;
        match self.manifest.kind {
            PluginKind::MetadataProvider => {}
        }
        let bindings =
            MetadataProvider::instantiate(&mut store, &self.component, &self.host.linker)
                .map_err(|e| call_error(&e))?;
        Ok((store, bindings))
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
        let (mut store, bindings) = self.instantiate()?;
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

    /// True when `url` is an http(s) URL on a host granted to this plugin.
    /// Kinora fetches nothing a plugin names (an image) unless this holds,
    /// so a plugin cannot reach other hosts through Kinora.
    pub fn may_fetch(&self, url: &str) -> bool {
        url::Url::parse(url).is_ok_and(|u| granted(&self.hosts, &u).is_ok())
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

fn call_error(e: &wasmtime::Error) -> PluginError {
    match e.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => PluginError::OutOfFuel,
        Some(trap) => PluginError::Trap(trap.to_string()),
        None => PluginError::Trap(format!("{e:#}")),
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
    if hosts.contains(&key) {
        Ok(())
    } else {
        Err(format!("{key} was not granted to this plugin"))
    }
}

impl kinora::plugin::types::Host for State {}

impl kinora::plugin::host::Host for State {
    fn log(&mut self, level: Level, message: String) {
        let message = clip(&message, 2000);
        let plugin = &self.plugin;
        match level {
            Level::Debug => tracing::debug!(plugin, "{message}"),
            Level::Info => tracing::info!(plugin, "{message}"),
            Level::Warn => tracing::warn!(plugin, "{message}"),
            Level::Error => tracing::error!(plugin, "{message}"),
        }
    }

    fn http_get(&mut self, url: String) -> std::result::Result<Response, String> {
        let parsed = url::Url::parse(&url).map_err(|e| format!("not a URL: {e}"))?;
        if let Err(e) = granted(&self.hosts, &parsed) {
            tracing::warn!(plugin = %self.plugin, url = %parsed.origin().ascii_serialization(), "refused a request: {e}");
            return Err(e);
        }
        if self.requests_left == 0 {
            return Err("too many requests in one call".into());
        }
        if Instant::now() >= self.deadline {
            return Err("the call has run out of time".into());
        }
        self.requests_left -= 1;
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
