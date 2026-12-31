//! DLNA/UPnP media servers on the local network: found with SSDP when the
//! Network page asks, browsed through their ContentDirectory service, and
//! played by their HTTP URLs. Nothing is saved: the servers found are kept
//! for this run of the app only.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use kinora_network::{DlnaClient, DlnaEntry, DlnaServer, dlna};
use serde::Serialize;
use tokio::task::JoinSet;

use crate::{CommandError, CommandResult};

const SEARCH_TIME: Duration = Duration::from_secs(3);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerEntry {
    #[serde(flatten)]
    pub entry: DlnaEntry,
    pub playable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerListing {
    pub server: DlnaServer,
    pub id: String,
    pub entries: Vec<MediaServerEntry>,
}

#[derive(Default)]
pub struct MediaServers {
    client: std::sync::LazyLock<DlnaClient>,
    /// Servers found or opened in this run, by description URL; `None`
    /// until the first search.
    found: Mutex<Option<HashMap<String, DlnaServer>>>,
}

impl MediaServers {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<HashMap<String, DlnaServer>>> {
        self.found.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sorted(map: &HashMap<String, DlnaServer>) -> Vec<DlnaServer> {
        let mut v: Vec<DlnaServer> = map.values().cloned().collect();
        v.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.location.cmp(&b.location))
        });
        // One entry per device: a server on several addresses answers on each.
        v.dedup_by(|b, a| !a.udn.is_empty() && a.udn == b.udn);
        v
    }

    /// The servers found so far; searches the network the first time, or
    /// whenever `refresh` is set.
    pub async fn list(&self, refresh: bool) -> CommandResult<Vec<DlnaServer>> {
        if !refresh && let Some(map) = self.lock().as_ref() {
            return Ok(Self::sorted(map));
        }
        let locations = dlna::discover(SEARCH_TIME).await?;
        let mut tasks = JoinSet::new();
        for location in locations {
            let client = self.client_handle();
            tasks.spawn(async move { (client.describe(&location).await, location) });
        }
        let mut map = HashMap::new();
        while let Some(done) = tasks.join_next().await {
            match done {
                Ok((Ok(server), _)) => {
                    map.insert(server.location.clone(), server);
                }
                // Routers and TVs answer too; only media libraries count.
                Ok((Err(e), location)) => {
                    tracing::debug!(%location, error = %e, "not a media server")
                }
                Err(e) => tracing::warn!(error = %e, "describing a media server failed"),
            }
        }
        let list = Self::sorted(&map);
        *self.lock() = Some(map);
        Ok(list)
    }

    fn client_handle(&self) -> DlnaClient {
        // reqwest clients are cheap handles to one connection pool.
        self.client.clone()
    }

    async fn server(&self, location: &str) -> CommandResult<DlnaServer> {
        if let Some(s) = self.lock().as_ref().and_then(|m| m.get(location)) {
            return Ok(s.clone());
        }
        // A server from an earlier visit (the page's address survives a
        // reload): read its description again.
        let server = self.client.describe(location).await?;
        self.lock()
            .get_or_insert_with(HashMap::new)
            .insert(server.location.clone(), server.clone());
        Ok(server)
    }

    pub async fn browse(&self, location: &str, id: &str) -> CommandResult<MediaServerListing> {
        if id.is_empty() || id.len() > 1024 {
            return Err(CommandError::Invalid("invalid folder id".into()));
        }
        let server = self.server(location).await?;
        let entries = self
            .client
            .browse(&server, id)
            .await?
            .into_iter()
            .map(|entry| MediaServerEntry {
                playable: entry.playable(),
                entry,
            })
            .collect();
        Ok(MediaServerListing {
            server,
            id: id.to_string(),
            entries,
        })
    }
}
