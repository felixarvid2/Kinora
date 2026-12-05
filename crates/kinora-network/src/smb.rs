//! A pool of SMB sessions, one per saved source, reconnected on demand.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, UNIX_EPOCH};

use smb2::{ClientConfig, SmbClient, Tree};
use tokio::sync::Mutex;

use crate::{NetworkError, Result, SmbLocation};

/// What it takes to reach one saved source.
#[derive(Clone)]
pub struct SmbSource {
    pub location: SmbLocation,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for SmbSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmbSource")
            .field("location", &self.location.uri())
            .field("username", &self.username)
            .field("password", &"<hidden>")
            .finish()
    }
}

/// A file or folder in a listing.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: Option<i64>,
}

struct Session {
    client: SmbClient,
    tree: Tree,
}

async fn open_session(source: &SmbSource) -> Result<Session> {
    let config = ClientConfig {
        addr: source.location.addr(),
        timeout: Duration::from_secs(8),
        username: source.username.clone(),
        password: source.password.clone(),
        ..Default::default()
    };
    let mut client = SmbClient::connect(config)
        .await
        .map_err(|e| match NetworkError::from(e) {
            NetworkError::Smb(m) | NetworkError::Unreachable(m) => NetworkError::Unreachable(m),
            other => other,
        })?;
    let tree = client.connect_share(&source.location.share).await?;
    Ok(Session { client, tree })
}

fn retryable(e: &NetworkError) -> bool {
    matches!(e, NetworkError::Unreachable(_) | NetworkError::Smb(_))
}

/// Sessions by source id. Each source has one session; operations on it
/// take turns, operations on different sources run in parallel. A session
/// that fails with a connection error is dropped and opened once more.
#[derive(Default)]
pub struct SmbPool {
    sources: StdMutex<HashMap<i64, SmbSource>>,
    sessions: StdMutex<HashMap<i64, Arc<Mutex<Option<Session>>>>>,
}

impl SmbPool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a source; an open session for it is closed.
    pub fn register(&self, id: i64, source: SmbSource) {
        self.sources.lock().unwrap().insert(id, source);
        self.sessions.lock().unwrap().remove(&id);
    }

    pub fn forget(&self, id: i64) {
        self.sources.lock().unwrap().remove(&id);
        self.sessions.lock().unwrap().remove(&id);
    }

    pub fn is_registered(&self, id: i64) -> bool {
        self.sources.lock().unwrap().contains_key(&id)
    }

    /// The source's own location.
    pub fn location(&self, id: i64) -> Option<SmbLocation> {
        self.sources
            .lock()
            .unwrap()
            .get(&id)
            .map(|s| s.location.clone())
    }

    /// The registered source that contains `location` (the one with the
    /// longest path when several do), and the path below it.
    pub fn resolve(&self, location: &SmbLocation) -> Option<(i64, String)> {
        self.sources
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, s)| {
                let rel = s.location.relative(location)?;
                Some((s.location.path.len(), *id, rel))
            })
            .max_by_key(|(len, id, _)| (*len, -*id))
            .map(|(_, id, rel)| (id, rel))
    }

    fn slot(&self, id: i64) -> Result<(SmbSource, Arc<Mutex<Option<Session>>>)> {
        let source = self
            .sources
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or_else(|| NetworkError::NotFound(format!("network source {id}")))?;
        let slot = self.sessions.lock().unwrap().entry(id).or_default().clone();
        Ok((source, slot))
    }

    /// The path inside the share for `relative` below the source's folder.
    fn share_path(source: &SmbSource, relative: &str) -> Result<String> {
        Ok(source.location.join(relative)?.path)
    }

    /// Run `op` with the source's session, reconnecting once if needed.
    async fn with_session<T, F>(&self, id: i64, op: F) -> Result<T>
    where
        F: for<'a> Fn(
            &'a mut Session,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<T>> + Send + 'a>,
        >,
    {
        let (source, slot) = self.slot(id)?;
        let mut guard = slot.lock().await;
        for attempt in 0..2 {
            if guard.is_none() {
                *guard = Some(open_session(&source).await?);
            }
            let session = guard.as_mut().expect("session just opened");
            match op(session).await {
                Ok(v) => return Ok(v),
                Err(e) if attempt == 0 && retryable(&e) => {
                    tracing::debug!(source = id, error = %e, "SMB session dropped; reconnecting");
                    *guard = None;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("the second attempt returns")
    }

    /// Folders and files at `relative` below the source's folder, folders
    /// first, by name.
    pub async fn list(&self, id: i64, relative: &str) -> Result<Vec<Entry>> {
        let (source, _) = self.slot(id)?;
        let path = Self::share_path(&source, relative)?;
        let mut entries = self
            .with_session(id, |s| {
                let path = path.clone();
                Box::pin(async move {
                    let mut tree = s.tree.clone();
                    Ok(s.client.list_directory(&mut tree, &path).await?)
                })
            })
            .await?
            .into_iter()
            .filter(|e| e.name != "." && e.name != "..")
            .map(|e| Entry {
                is_dir: e.is_directory,
                size: e.size,
                modified: e
                    .modified
                    .to_system_time()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64),
                name: e.name,
            })
            .collect::<Vec<_>>();
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    /// Open `relative` for positioned reads. The reader does not hold the
    /// pool's lock, so several can read at once.
    pub async fn reader(&self, id: i64, relative: &str) -> Result<smb2::FileReader> {
        let (source, _) = self.slot(id)?;
        let path = Self::share_path(&source, relative)?;
        self.with_session(id, |s| {
            let path = path.clone();
            Box::pin(async move {
                let tree = s.tree.clone();
                Ok(s.client.open_file_reader(&tree, &path).await?)
            })
        })
        .await
    }

    /// Check that a source can be reached with its credentials and that its
    /// folder exists.
    pub async fn test(source: &SmbSource) -> Result<usize> {
        let mut s = open_session(source).await?;
        let mut tree = s.tree.clone();
        let n = s
            .client
            .list_directory(&mut tree, &source.location.path)
            .await?
            .len();
        Ok(n)
    }
}
