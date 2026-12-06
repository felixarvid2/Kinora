//! Saved network locations: SMB shares and WebDAV folders browsed and
//! played without OS mounts. Passwords live in the OS keychain; the database keeps only the
//! keychain entry's name. Files play through the local streaming proxy,
//! while history and resume points use the file's `smb://` address, so they
//! survive restarts (the proxy's port and token change on every start).

use std::sync::Arc;

use kinora_core::MediaKind;
use kinora_core::remote::{RemoteFs, is_remote};
use kinora_db::{Database, LibraryFolder, NetworkSource};
use kinora_network::{
    CredentialStore, DavLocation, DavPool, DavSource, Entry, KeyringStore, NetworkError, NetworkFs,
    Pools, SmbLocation, SmbPool, SmbSource, StreamProxy, is_dav_address, new_reference,
};
use serde::Serialize;

use crate::{CommandError, CommandResult};

impl From<NetworkError> for CommandError {
    fn from(e: NetworkError) -> Self {
        match e {
            NetworkError::NotFound(_) => Self::NotFound(e.to_string()),
            NetworkError::InvalidAddress(_)
            | NetworkError::AuthFailed
            | NetworkError::AccessDenied(_)
            | NetworkError::Unreachable(_) => Self::Invalid(e.to_string()),
            NetworkError::Keychain(_) => Self::Internal(format!(
                "the password could not be read from or saved to the system keychain ({e})"
            )),
            NetworkError::Smb(_) | NetworkError::Io(_) => Self::Invalid(e.to_string()),
        }
    }
}

/// One file or folder of a listing, with the address to play it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEntry {
    #[serde(flatten)]
    pub entry: Entry,
    /// `smb://…` address of the entry.
    pub location: String,
    /// A file Kinora can play (by extension).
    pub playable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkListing {
    pub source: NetworkSource,
    /// Path below the source's folder, `/`-separated, `""` at the top.
    pub path: String,
    pub location: String,
    pub entries: Vec<NetworkEntry>,
}

pub struct NetworkService {
    pools: Pools,
    proxy: Arc<StreamProxy>,
    creds: Arc<dyn CredentialStore>,
}

fn playable(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        let ext = ext.to_ascii_lowercase();
        MediaKind::playable_extensions().any(|e| e == ext)
    })
}

/// An address on either kind of share.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Addr {
    Smb(SmbLocation),
    Dav(DavLocation),
}

impl Addr {
    fn parse(uri: &str) -> Result<Self, NetworkError> {
        if is_dav_address(uri) {
            DavLocation::parse(uri).map(Addr::Dav)
        } else {
            SmbLocation::parse(uri).map(Addr::Smb)
        }
    }

    /// The `network_sources.kind` for this address.
    fn kind(&self) -> &'static str {
        match self {
            Addr::Smb(_) => "smb",
            Addr::Dav(_) => "webdav",
        }
    }

    fn uri(&self) -> String {
        match self {
            Addr::Smb(l) => l.uri(),
            Addr::Dav(l) => l.uri(),
        }
    }

    fn depth(&self) -> usize {
        match self {
            Addr::Smb(l) => l.path.len(),
            Addr::Dav(l) => l.path.len(),
        }
    }

    fn join(&self, relative: &str) -> Result<Self, NetworkError> {
        Ok(match self {
            Addr::Smb(l) => Addr::Smb(l.join(relative)?),
            Addr::Dav(l) => Addr::Dav(l.join(relative)?),
        })
    }

    fn relative(&self, other: &Addr) -> Option<String> {
        match (self, other) {
            (Addr::Smb(a), Addr::Smb(b)) => a.relative(b),
            (Addr::Dav(a), Addr::Dav(b)) => a.relative(b),
            _ => None,
        }
    }
}

impl NetworkService {
    /// Start the streaming proxy. Sources are connected when first used.
    pub async fn start() -> std::io::Result<Self> {
        Self::with_store(Arc::new(KeyringStore)).await
    }

    pub async fn with_store(creds: Arc<dyn CredentialStore>) -> std::io::Result<Self> {
        let pools = Pools {
            smb: Arc::new(SmbPool::new()),
            dav: Arc::new(DavPool::new()),
        };
        let proxy = StreamProxy::start(pools.clone()).await?;
        Ok(Self {
            pools,
            proxy,
            creds,
        })
    }

    async fn connect_test(
        &self,
        addr: &Addr,
        username: &str,
        password: &str,
    ) -> CommandResult<usize> {
        Ok(match addr {
            Addr::Smb(l) => {
                SmbPool::test(&SmbSource {
                    location: l.clone(),
                    username: username.into(),
                    password: password.into(),
                })
                .await?
            }
            Addr::Dav(l) => {
                self.pools
                    .dav
                    .test(&DavSource {
                        location: l.clone(),
                        username: username.into(),
                        password: password.into(),
                    })
                    .await?
            }
        })
    }

    fn register(&self, id: i64, addr: Addr, username: &str, password: &str) {
        match addr {
            Addr::Smb(location) => self.pools.smb.register(
                id,
                SmbSource {
                    location,
                    username: username.into(),
                    password: password.into(),
                },
            ),
            Addr::Dav(location) => self.pools.dav.register(
                id,
                DavSource {
                    location,
                    username: username.into(),
                    password: password.into(),
                },
            ),
        }
    }

    fn is_registered(&self, id: i64) -> bool {
        self.pools.smb.is_registered(id) || self.pools.dav.is_registered(id)
    }

    async fn list(&self, id: i64, relative: &str) -> CommandResult<Vec<Entry>> {
        Ok(if self.pools.dav.is_registered(id) {
            self.pools.dav.list(id, relative).await?
        } else {
            self.pools.smb.list(id, relative).await?
        })
    }

    /// Connect with these details without saving anything. Returns how many
    /// entries the folder has.
    pub async fn test(
        &self,
        uri: &str,
        username: Option<&str>,
        password: Option<&str>,
    ) -> CommandResult<usize> {
        let addr = Addr::parse(uri)?;
        self.connect_test(&addr, username.unwrap_or("").trim(), password.unwrap_or(""))
            .await
    }

    /// Check the details, then save the location and its password.
    pub async fn add(
        &self,
        db: &Database,
        name: &str,
        uri: &str,
        username: Option<&str>,
        password: Option<&str>,
    ) -> CommandResult<NetworkSource> {
        let addr = Addr::parse(uri)?;
        let username = username.unwrap_or("").trim();
        let password = password.unwrap_or("");
        if name.trim().is_empty() {
            return Err(CommandError::Invalid(
                "a network location needs a name".into(),
            ));
        }
        self.connect_test(&addr, username, password).await?;
        let reference = if password.is_empty() {
            None
        } else {
            let r = new_reference();
            self.creds.set(&r, password)?;
            Some(r)
        };
        let user = (!username.is_empty()).then_some(username);
        let saved = match db
            .add_network_source(name, addr.kind(), &addr.uri(), user, reference.as_deref())
            .await
        {
            Ok(s) => s,
            Err(e) => {
                if let Some(r) = &reference {
                    let _ = self.creds.delete(r);
                }
                return Err(e.into());
            }
        };
        self.register(saved.id, addr, username, password);
        tracing::info!(id = saved.id, uri = %saved.uri, kind = %saved.kind, "network location added");
        Ok(saved)
    }

    /// Delete the location and its keychain entry.
    pub async fn remove(&self, db: &Database, id: i64) -> CommandResult<()> {
        let removed = db.remove_network_source(id).await?;
        self.pools.smb.forget(id);
        self.pools.dav.forget(id);
        if let Some(r) = removed.credential_ref
            && let Err(e) = self.creds.delete(&r)
        {
            tracing::warn!(id, error = %e, "could not delete a keychain entry");
        }
        Ok(())
    }

    /// Make sure a pool knows the source, reading its password from the
    /// keychain the first time.
    async fn ensure(&self, db: &Database, id: i64) -> CommandResult<NetworkSource> {
        let saved = db.get_network_source(id).await?;
        if saved.kind != "smb" && saved.kind != "webdav" {
            return Err(CommandError::Invalid(format!(
                "{} locations are not supported yet",
                saved.kind
            )));
        }
        if !self.is_registered(id) {
            let password = match &saved.credential_ref {
                Some(r) => self.creds.get(r)?.ok_or_else(|| {
                    CommandError::Invalid(format!(
                        "the password for {} is missing from the system keychain; remove the location and add it again",
                        saved.name
                    ))
                })?,
                None => String::new(),
            };
            let addr = Addr::parse(&saved.uri)?;
            self.register(id, addr, saved.username.as_deref().unwrap_or(""), &password);
        }
        Ok(saved)
    }

    /// The folder `path` below source `id`.
    pub async fn browse(
        &self,
        db: &Database,
        id: i64,
        path: &str,
    ) -> CommandResult<NetworkListing> {
        let source = self.ensure(db, id).await?;
        let base = Addr::parse(&source.uri)?;
        let here = base.join(path)?;
        let path = base.relative(&here).unwrap_or_default();
        let entries = self
            .list(id, &path)
            .await?
            .into_iter()
            .map(|entry| {
                let location = here.join(&entry.name).map(|l| l.uri()).unwrap_or_default();
                NetworkEntry {
                    playable: !entry.is_dir && playable(&entry.name),
                    location,
                    entry,
                }
            })
            .collect();
        Ok(NetworkListing {
            location: here.uri(),
            source,
            path,
            entries,
        })
    }

    /// The saved source that contains `target` (the deepest one when
    /// several do) and the path below it.
    async fn covering(&self, db: &Database, target: &Addr) -> CommandResult<Option<(i64, String)>> {
        Ok(db
            .list_network_sources()
            .await?
            .into_iter()
            .filter(|s| s.kind == target.kind())
            .filter_map(|s| {
                let base = Addr::parse(&s.uri).ok()?;
                let relative = base.relative(target)?;
                Some((base.depth(), s.id, relative))
            })
            .max_by_key(|(len, id, _)| (*len, -*id))
            .map(|(_, id, rel)| (id, rel)))
    }

    /// Check a share folder before it is added to a library: it must lie in
    /// a saved location and be readable. Returns its canonical address.
    pub async fn library_folder(&self, db: &Database, uri: &str) -> CommandResult<String> {
        let target = Addr::parse(uri)?;
        let Some((id, relative)) = self.covering(db, &target).await? else {
            return Err(CommandError::Invalid(format!(
                "{} is not inside a saved network location; add the share on the Network page first",
                target.uri()
            )));
        };
        self.ensure(db, id).await?;
        self.list(id, &relative).await?;
        Ok(target.uri())
    }

    /// Network access for scanning these folders, with the saved locations
    /// they lie in connected. `None` when every folder is local.
    pub async fn remote_for(
        &self,
        db: &Database,
        folders: &[LibraryFolder],
    ) -> Option<Arc<dyn RemoteFs>> {
        let mut any = false;
        for f in folders.iter().filter(|f| is_remote(&f.path)) {
            any = true;
            let covering = match Addr::parse(&f.path) {
                Ok(target) => self.covering(db, &target).await,
                Err(e) => Err(e.into()),
            };
            match covering {
                Ok(Some((id, _))) => {
                    if let Err(e) = self.ensure(db, id).await {
                        tracing::warn!(folder = %f.path, error = %e, "cannot connect a network library folder");
                    }
                }
                Ok(None) => {
                    tracing::warn!(folder = %f.path, "no saved network location covers this library folder")
                }
                Err(e) => {
                    tracing::warn!(folder = %f.path, error = %e, "invalid network library folder")
                }
            }
        }
        any.then(|| {
            Arc::new(NetworkFs::new(self.pools.clone(), self.proxy.clone())) as Arc<dyn RemoteFs>
        })
    }

    /// For an `smb://` address, or an `http(s)://` one inside a saved
    /// WebDAV location: its canonical address and the proxy URL that
    /// serves it. Anything else is returned unchanged, without a stream URL
    /// (mpv opens it itself, as for any stream).
    pub async fn resolve(
        &self,
        db: &Database,
        location: &str,
    ) -> CommandResult<(String, Option<String>)> {
        let lower = location.trim_start().to_ascii_lowercase();
        let smb = lower.starts_with("smb://") || location.starts_with("\\\\");
        if !smb && !is_dav_address(location) {
            return Ok((location.to_string(), None));
        }
        let target = match Addr::parse(location) {
            Ok(t) => t,
            // An ordinary stream URL (query strings, credentials) stays as it is.
            Err(_) if !smb => return Ok((location.to_string(), None)),
            Err(e) => return Err(e.into()),
        };
        let Some((id, relative)) = self.covering(db, &target).await? else {
            if smb {
                tracing::info!(location = %target.uri(), "no saved network location covers this address; mpv will open it directly");
                return Ok((target.uri(), None));
            }
            return Ok((location.to_string(), None));
        };
        self.ensure(db, id).await?;
        Ok((target.uri(), Some(self.proxy.url(id, &relative))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_both_kinds() {
        let smb = Addr::parse("smb://nas/media").unwrap();
        let dav = Addr::parse("https://nas/dav").unwrap();
        assert_eq!((smb.kind(), dav.kind()), ("smb", "webdav"));
        let film = dav.join("Movies/Heat (1995).mkv").unwrap();
        assert_eq!(film.uri(), "https://nas/dav/Movies/Heat (1995).mkv");
        assert_eq!(
            dav.relative(&film).as_deref(),
            Some("Movies/Heat (1995).mkv")
        );
        assert_eq!(smb.relative(&film), None);
    }

    #[test]
    fn playable_by_extension() {
        assert!(playable("Harbour Lights.MKV"));
        assert!(playable("song.flac"));
        assert!(!playable("poster.jpg") && !playable("README"));
    }
}
