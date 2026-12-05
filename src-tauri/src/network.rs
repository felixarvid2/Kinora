//! Saved network locations: SMB shares browsed and played without OS
//! mounts. Passwords live in the OS keychain; the database keeps only the
//! keychain entry's name. Files play through the local streaming proxy,
//! while history and resume points use the file's `smb://` address, so they
//! survive restarts (the proxy's port and token change on every start).

use std::sync::Arc;

use kinora_core::MediaKind;
use kinora_core::remote::{RemoteFs, is_remote};
use kinora_db::{Database, LibraryFolder, NetworkSource};
use kinora_network::{
    CredentialStore, Entry, KeyringStore, NetworkError, SmbFs, SmbLocation, SmbPool, SmbSource,
    StreamProxy, new_reference,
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
    pool: Arc<SmbPool>,
    proxy: Arc<StreamProxy>,
    creds: Arc<dyn CredentialStore>,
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
        Self::with_store(Arc::new(KeyringStore)).await
    }

    pub async fn with_store(creds: Arc<dyn CredentialStore>) -> std::io::Result<Self> {
        let pool = Arc::new(SmbPool::new());
        let proxy = StreamProxy::start(pool.clone()).await?;
        Ok(Self { pool, proxy, creds })
    }

    fn smb_source(
        uri: &str,
        username: Option<&str>,
        password: Option<&str>,
    ) -> CommandResult<SmbSource> {
        Ok(SmbSource {
            location: SmbLocation::parse(uri)?,
            username: username.unwrap_or("").trim().to_string(),
            password: password.unwrap_or("").to_string(),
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
        let source = Self::smb_source(uri, username, password)?;
        Ok(SmbPool::test(&source).await?)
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
        let source = Self::smb_source(uri, username, password)?;
        if name.trim().is_empty() {
            return Err(CommandError::Invalid(
                "a network location needs a name".into(),
            ));
        }
        SmbPool::test(&source).await?;
        let reference = if source.password.is_empty() {
            None
        } else {
            let r = new_reference();
            self.creds.set(&r, &source.password)?;
            Some(r)
        };
        let user = (!source.username.is_empty()).then_some(source.username.as_str());
        let saved = match db
            .add_network_source(
                name,
                "smb",
                &source.location.uri(),
                user,
                reference.as_deref(),
            )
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
        self.pool.register(saved.id, source);
        tracing::info!(id = saved.id, uri = %saved.uri, "network location added");
        Ok(saved)
    }

    /// Delete the location and its keychain entry.
    pub async fn remove(&self, db: &Database, id: i64) -> CommandResult<()> {
        let removed = db.remove_network_source(id).await?;
        self.pool.forget(id);
        if let Some(r) = removed.credential_ref
            && let Err(e) = self.creds.delete(&r)
        {
            tracing::warn!(id, error = %e, "could not delete a keychain entry");
        }
        Ok(())
    }

    /// Make sure the pool knows the source, reading its password from the
    /// keychain the first time.
    async fn ensure(&self, db: &Database, id: i64) -> CommandResult<NetworkSource> {
        let saved = db.get_network_source(id).await?;
        if saved.kind != "smb" {
            return Err(CommandError::Invalid(format!(
                "{} locations are not supported yet",
                saved.kind
            )));
        }
        if !self.pool.is_registered(id) {
            let password = match &saved.credential_ref {
                Some(r) => Some(self.creds.get(r)?.ok_or_else(|| {
                    CommandError::Invalid(format!(
                        "the password for {} is missing from the system keychain; remove the location and add it again",
                        saved.name
                    ))
                })?),
                None => None,
            };
            let source =
                Self::smb_source(&saved.uri, saved.username.as_deref(), password.as_deref())?;
            self.pool.register(id, source);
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
        let base = SmbLocation::parse(&source.uri)?;
        let here = base.join(path)?;
        let path = base.relative(&here).unwrap_or_default();
        let entries = self
            .pool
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
    async fn covering(
        &self,
        db: &Database,
        target: &SmbLocation,
    ) -> CommandResult<Option<(i64, String)>> {
        Ok(db
            .list_network_sources()
            .await?
            .into_iter()
            .filter(|s| s.kind == "smb")
            .filter_map(|s| {
                let base = SmbLocation::parse(&s.uri).ok()?;
                let relative = base.relative(target)?;
                Some((base.path.len(), s.id, relative))
            })
            .max_by_key(|(len, id, _)| (*len, -*id))
            .map(|(_, id, rel)| (id, rel)))
    }

    /// Check a share folder before it is added to a library: it must lie in
    /// a saved location and be readable. Returns its canonical address.
    pub async fn library_folder(&self, db: &Database, uri: &str) -> CommandResult<String> {
        let target = SmbLocation::parse(uri)?;
        let Some((id, relative)) = self.covering(db, &target).await? else {
            return Err(CommandError::Invalid(format!(
                "{} is not inside a saved network location; add the share on the Network page first",
                target.uri()
            )));
        };
        self.ensure(db, id).await?;
        self.pool.list(id, &relative).await?;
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
            let covering = match SmbLocation::parse(&f.path) {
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
            Arc::new(SmbFs::new(self.pool.clone(), self.proxy.clone())) as Arc<dyn RemoteFs>
        })
    }

    /// For an `smb://` location inside a saved source: its canonical
    /// address and the proxy URL that serves it. Anything else is returned
    /// unchanged, without a stream URL (mpv opens it itself).
    pub async fn resolve(
        &self,
        db: &Database,
        location: &str,
    ) -> CommandResult<(String, Option<String>)> {
        let lower = location.trim_start().to_ascii_lowercase();
        if !lower.starts_with("smb://") && !location.starts_with("\\\\") {
            return Ok((location.to_string(), None));
        }
        let target = SmbLocation::parse(location)?;
        let Some((id, relative)) = self.covering(db, &target).await? else {
            tracing::info!(location = %target.uri(), "no saved network location covers this address; mpv will open it directly");
            return Ok((target.uri(), None));
        };
        self.ensure(db, id).await?;
        Ok((target.uri(), Some(self.proxy.url(id, &relative))))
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
