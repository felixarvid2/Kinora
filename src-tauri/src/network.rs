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
    Entry, NetworkError, NetworkFs, SavedShare, ShareAddr as Addr, Shares, is_dav_address,
    new_reference,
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
    shares: Shares,
}

/// The database row as the share code takes it.
fn saved(s: &NetworkSource) -> SavedShare<'_> {
    SavedShare {
        id: s.id,
        name: &s.name,
        kind: &s.kind,
        uri: &s.uri,
        username: s.username.as_deref(),
        credential_ref: s.credential_ref.as_deref(),
    }
}

fn playable(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        let ext = ext.to_ascii_lowercase();
        MediaKind::playable_extensions().any(|e| e == ext)
    })
}

impl NetworkService {
    /// Start the streaming proxy. Sources are connected when first used.
    pub async fn start() -> std::io::Result<Self> {
        Ok(Self {
            shares: Shares::start().await?,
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
        Ok(self
            .shares
            .test(&addr, username.unwrap_or("").trim(), password.unwrap_or(""))
            .await?)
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
        self.shares.test(&addr, username, password).await?;
        let reference = if password.is_empty() {
            None
        } else {
            let r = new_reference();
            self.shares.creds.set(&r, password)?;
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
                    let _ = self.shares.creds.delete(r);
                }
                return Err(e.into());
            }
        };
        self.shares.register(saved.id, addr, username, password);
        tracing::info!(id = saved.id, uri = %saved.uri, kind = %saved.kind, "network location added");
        Ok(saved)
    }

    /// Delete the location and its keychain entry.
    pub async fn remove(&self, db: &Database, id: i64) -> CommandResult<()> {
        let removed = db.remove_network_source(id).await?;
        self.shares.forget(id);
        if let Some(r) = removed.credential_ref
            && let Err(e) = self.shares.creds.delete(&r)
        {
            tracing::warn!(id, error = %e, "could not delete a keychain entry");
        }
        Ok(())
    }

    /// Make sure a pool knows the source, reading its password from the
    /// keychain the first time.
    async fn ensure(&self, db: &Database, id: i64) -> CommandResult<NetworkSource> {
        let source = db.get_network_source(id).await?;
        self.shares.connect(&saved(&source))?;
        Ok(source)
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
            .shares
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
        let sources = db.list_network_sources().await?;
        let list: Vec<SavedShare<'_>> = sources.iter().map(saved).collect();
        Ok(Shares::covering(&list, target))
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
        self.shares.list(id, &relative).await?;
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
            Arc::new(NetworkFs::new(
                self.shares.pools.clone(),
                self.shares.proxy.clone(),
            )) as Arc<dyn RemoteFs>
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
        Ok((target.uri(), Some(self.shares.proxy.url(id, &relative))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playable_by_extension() {
        assert!(playable("Harbour Lights.MKV"));
        assert!(playable("song.flac"));
        assert!(!playable("poster.jpg") && !playable("README"));
    }
}
