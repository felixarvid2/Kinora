//! Kinora's plugin host.
//!
//! A plugin is a folder with a manifest (`kinora-plugin.toml`, see
//! [`Manifest`]) and a WebAssembly component that targets a world in
//! `wit/plugin.wit`. Components run in wasmtime with nothing linked but
//! Kinora's own `host` interface: no WASI, so no filesystem, clock,
//! environment or sockets. Network access is a host call that reaches only
//! the hosts the user granted. Every call runs in a fresh instance with a
//! fuel budget and a memory cap, so a plugin that loops, grows or traps
//! ends that call with an error and nothing else.

mod host;
mod manifest;

pub use host::{
    ActionItem, ActionOutcome, Candidate, FetchedPage, ItemAction, Limits, LoadedPlugin,
    MAX_COMPONENT_BYTES, MAX_SUBTITLE_BYTES, MediaKind, PluginHost, SearchQuery, SubtitleFormat,
    SubtitleQuery, SubtitleResult, check_link, check_subtitle,
};
pub use manifest::{
    API_VERSION, MANIFEST_FILE, Manifest, Permission, PluginKind, Requested, valid_id,
};

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("plugin manifest: {0}")]
    Manifest(String),
    #[error("{0}")]
    Permission(String),
    #[error("the plugin could not be loaded: {0}")]
    Load(String),
    #[error("the plugin used up its time for this call")]
    OutOfFuel,
    #[error("the plugin stopped with an error: {0}")]
    Trap(String),
    #[error("the plugin reported: {0}")]
    Plugin(String),
}

pub type Result<T> = std::result::Result<T, PluginError>;
