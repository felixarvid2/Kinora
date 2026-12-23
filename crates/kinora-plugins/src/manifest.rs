//! `kinora-plugin.toml`: what a plugin is and what it asks to be allowed.
//!
//! The manifest is read and shown to the user before any of the plugin's
//! code is compiled or run.

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{PluginError, Result};

/// The file name of a plugin's manifest, in the plugin's folder.
pub const MANIFEST_FILE: &str = "kinora-plugin.toml";

/// The version of `wit/plugin.wit` this host implements.
pub const API_VERSION: &str = "0.1";

const MAX_NETWORK_HOSTS: usize = 16;
const MAX_MANIFEST_BYTES: u64 = 64 << 10;

/// What a plugin does, which decides the world its component must target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    /// Finds metadata for library items (`metadata-provider` world).
    MetadataProvider,
    /// Finds subtitles for what is playing (`subtitle-provider` world).
    SubtitleProvider,
    /// Offers actions in an item page's menu (`item-actions` world).
    ItemActions,
    /// Provides catalogs, metadata, streams and subtitles to Kinora's Streams page.
    StreamProvider,
}

/// Permissions a plugin asks for. Anything not listed is not available.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requested {
    /// Hosts the plugin may send GET requests to: `api.example.org`, or
    /// `host:port` for a port other than 80/443. No wildcards.
    #[serde(default)]
    pub network: Vec<String>,
}

/// A parsed and checked manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Reverse-DNS id, e.g. `org.example.films`.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// Must be [`API_VERSION`].
    pub api: String,
    pub kind: PluginKind,
    /// The component's file name, beside the manifest.
    pub component: String,
    #[serde(default)]
    pub permissions: Requested,
}

/// One permission, as stored in `plugins.granted_permissions`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    /// GET requests to this host (`host` or `host:port`).
    Network(String),
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Permission::Network(host) => write!(f, "network:{host}"),
        }
    }
}

impl std::str::FromStr for Permission {
    type Err = PluginError;

    fn from_str(s: &str) -> Result<Self> {
        match s.split_once(':') {
            Some(("network", host)) => {
                check_host(host)?;
                Ok(Permission::Network(host.to_string()))
            }
            _ => Err(PluginError::Manifest(format!("unknown permission {s:?}"))),
        }
    }
}

impl Serialize for Permission {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Permission {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl Manifest {
    /// Read and check `dir/kinora-plugin.toml`.
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(MANIFEST_FILE);
        let bytes =
            crate::host::read_file(&path, MAX_MANIFEST_BYTES).map_err(PluginError::Manifest)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| PluginError::Manifest(format!("{} is not UTF-8", path.display())))?;
        Self::parse(&text)
    }

    /// Parse and check a manifest's text.
    pub fn parse(text: &str) -> Result<Self> {
        let manifest: Manifest =
            toml::from_str(text).map_err(|e| PluginError::Manifest(e.to_string()))?;
        manifest.check()?;
        Ok(manifest)
    }

    fn check(&self) -> Result<()> {
        let bad = |m: String| Err(PluginError::Manifest(m));
        if !valid_id(&self.id) {
            return bad(format!(
                "id {:?} must be reverse-DNS: lowercase letters, digits and hyphens in two or more dot-separated parts",
                self.id
            ));
        }
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || self.name.chars().any(char::is_control)
        {
            return bad("name must be 1 to 64 printable characters".into());
        }
        if self.version.is_empty()
            || self.version.len() > 32
            || !self
                .version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        {
            return bad(format!("version {:?} is not valid", self.version));
        }
        for (field, value, max) in [
            ("description", &self.description, 500),
            ("author", &self.author, 100),
        ] {
            if value.chars().count() > max || value.chars().any(|c| c.is_control() && c != '\n') {
                return bad(format!(
                    "{field} must be at most {max} printable characters"
                ));
            }
        }
        if self.api != API_VERSION {
            return bad(format!(
                "the plugin targets API {:?}; this version of Kinora supports {API_VERSION:?}",
                self.api
            ));
        }
        let c = &self.component;
        let expected = match self.kind {
            PluginKind::StreamProvider => ".js",
            _ => ".wasm",
        };
        if !c.ends_with(expected)
            || c.starts_with('.')
            || c.contains(['/', '\\', ':'])
            || c.chars().any(char::is_control)
        {
            return bad(format!(
                "component {c:?} must be a {expected} file name beside the manifest"
            ));
        }
        if self.permissions.network.len() > MAX_NETWORK_HOSTS {
            return bad(format!("at most {MAX_NETWORK_HOSTS} network hosts"));
        }
        for host in &self.permissions.network {
            check_host(host)?;
        }
        Ok(())
    }

    /// Every permission the plugin asks for.
    pub fn requested(&self) -> Vec<Permission> {
        let mut all: Vec<Permission> = self
            .permissions
            .network
            .iter()
            .map(|h| Permission::Network(h.clone()))
            .collect();
        all.sort();
        all.dedup();
        all
    }
}

/// Whether `id` has the reverse-DNS form plugin ids must have.
pub fn valid_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    id.len() <= 128
        && parts.len() >= 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

/// `host` or `host:port`: a lowercase DNS name or an IPv4 address, no
/// scheme, path, user or wildcard.
pub(crate) fn check_host(entry: &str) -> Result<()> {
    if entry == "*" {
        return Ok(());
    }
    let bad = || {
        Err(PluginError::Manifest(format!(
            "network host {entry:?} must be a lowercase host name, optionally with :port, or *"
        )))
    };
    let (host, port) = match entry.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (entry, None),
    };
    if let Some(p) = port
        && !p.parse::<u16>().is_ok_and(|p| p > 0)
    {
        return bad();
    }
    let label_ok = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    if host.is_empty() || host.len() > 253 || !host.split('.').all(label_ok) {
        return bad();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "org.example.films"
name = "Example films"
version = "0.1.0"
api = "0.1"
kind = "metadata-provider"
component = "plugin.wasm"

[permissions]
network = ["api.example.org", "127.0.0.1:8080"]
"#;

    #[test]
    fn a_manifest_lists_what_it_asks_for() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.kind, PluginKind::MetadataProvider);
        let shown: Vec<String> = m.requested().iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["network:127.0.0.1:8080", "network:api.example.org"]);
        let back: Vec<Permission> =
            serde_json::from_str(&serde_json::to_string(&m.requested()).unwrap()).unwrap();
        assert_eq!(back, m.requested());
    }

    #[test]
    fn bad_manifests_are_refused() {
        for (from, to) in [
            ("org.example.films", "films"),
            ("org.example.films", "Org.Example"),
            ("\"0.1\"\nkind", "\"9.9\"\nkind"),
            ("plugin.wasm", "../plugin.wasm"),
            ("plugin.wasm", "dir/plugin.wasm"),
            ("plugin.wasm", "plugin.so"),
            ("\"api.example.org\"", "\"*.example.org\""),
            ("\"api.example.org\"", "\"https://api.example.org\""),
            ("\"api.example.org\"", "\"api.example.org/path\""),
            ("\"api.example.org\"", "\"user@api.example.org\""),
            ("\"api.example.org\"", "\"API.example.org\""),
            ("\"127.0.0.1:8080\"", "\"127.0.0.1:0\""),
            ("[permissions]", "[permissions]\nfiles = [\"/\"]"),
            ("metadata-provider", "anything"),
        ] {
            let text = GOOD.replacen(from, to, 1);
            assert_ne!(text, GOOD, "{from}");
            assert!(Manifest::parse(&text).is_err(), "accepted {to}");
        }
        assert!("files:/".parse::<Permission>().is_err());
        assert_eq!(
            "network:*".parse::<Permission>().unwrap().to_string(),
            "network:*"
        );
    }

    #[test]
    fn stream_plugins_are_javascript_and_may_ask_for_any_host() {
        let text = GOOD
            .replace("metadata-provider", "stream-provider")
            .replace("plugin.wasm", "plugin.js")
            .replace(
                "network = [\"api.example.org\", \"127.0.0.1:8080\"]",
                "network = [\"*\"]",
            );
        let m = Manifest::parse(&text).unwrap();
        assert_eq!(m.kind, PluginKind::StreamProvider);
        assert_eq!(m.requested().len(), 1);
        assert_eq!(m.requested()[0].to_string(), "network:*");
        // A stream plugin needs a script, and a WASM plugin needs a component.
        assert!(Manifest::parse(&text.replace("plugin.js", "plugin.wasm")).is_err());
        assert!(Manifest::parse(&GOOD.replace("plugin.wasm", "plugin.js")).is_err());
    }
}
