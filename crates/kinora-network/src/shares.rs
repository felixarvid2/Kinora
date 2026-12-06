//! Saved network locations (SMB shares and WebDAV folders) connected on
//! demand: the pools that read them, the local stream proxy that serves
//! their files, and the keychain that holds their passwords. Used by the
//! desktop app and by the media server, which share the saved locations
//! through the library database.

use std::sync::Arc;

use crate::{
    CredentialStore, DavLocation, DavPool, DavSource, Entry, KeyringStore, NetworkError, Pools,
    Result, SmbLocation, SmbPool, SmbSource, StreamProxy, Ticket, is_dav_address,
};

/// An address on either kind of share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareAddr {
    Smb(SmbLocation),
    Dav(DavLocation),
}

impl ShareAddr {
    pub fn parse(uri: &str) -> Result<Self> {
        if is_dav_address(uri) {
            DavLocation::parse(uri).map(ShareAddr::Dav)
        } else {
            SmbLocation::parse(uri).map(ShareAddr::Smb)
        }
    }

    /// The `network_sources.kind` for this address.
    pub fn kind(&self) -> &'static str {
        match self {
            ShareAddr::Smb(_) => "smb",
            ShareAddr::Dav(_) => "webdav",
        }
    }

    pub fn uri(&self) -> String {
        match self {
            ShareAddr::Smb(l) => l.uri(),
            ShareAddr::Dav(l) => l.uri(),
        }
    }

    pub fn depth(&self) -> usize {
        match self {
            ShareAddr::Smb(l) => l.path.len(),
            ShareAddr::Dav(l) => l.path.len(),
        }
    }

    pub fn join(&self, relative: &str) -> Result<Self> {
        Ok(match self {
            ShareAddr::Smb(l) => ShareAddr::Smb(l.join(relative)?),
            ShareAddr::Dav(l) => ShareAddr::Dav(l.join(relative)?),
        })
    }

    /// The path of `other` below this address, if it lies inside it.
    pub fn relative(&self, other: &ShareAddr) -> Option<String> {
        match (self, other) {
            (ShareAddr::Smb(a), ShareAddr::Smb(b)) => a.relative(b),
            (ShareAddr::Dav(a), ShareAddr::Dav(b)) => a.relative(b),
            _ => None,
        }
    }
}

/// A saved location, as the database keeps it.
#[derive(Debug, Clone, Copy)]
pub struct SavedShare<'a> {
    pub id: i64,
    pub name: &'a str,
    /// `smb` or `webdav`.
    pub kind: &'a str,
    pub uri: &'a str,
    pub username: Option<&'a str>,
    /// Names the keychain entry with the password; `None` for guests.
    pub credential_ref: Option<&'a str>,
}

pub struct Shares {
    pub pools: Pools,
    pub proxy: Arc<StreamProxy>,
    pub creds: Arc<dyn CredentialStore>,
}

impl Shares {
    /// Start the stream proxy, with passwords from the OS keychain.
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

    /// Connect with these details without registering anything. Returns
    /// how many entries the folder has.
    pub async fn test(&self, addr: &ShareAddr, username: &str, password: &str) -> Result<usize> {
        match addr {
            ShareAddr::Smb(l) => {
                SmbPool::test(&SmbSource {
                    location: l.clone(),
                    username: username.into(),
                    password: password.into(),
                })
                .await
            }
            ShareAddr::Dav(l) => {
                self.pools
                    .dav
                    .test(&DavSource {
                        location: l.clone(),
                        username: username.into(),
                        password: password.into(),
                    })
                    .await
            }
        }
    }

    pub fn register(&self, id: i64, addr: ShareAddr, username: &str, password: &str) {
        match addr {
            ShareAddr::Smb(location) => self.pools.smb.register(
                id,
                SmbSource {
                    location,
                    username: username.into(),
                    password: password.into(),
                },
            ),
            ShareAddr::Dav(location) => self.pools.dav.register(
                id,
                DavSource {
                    location,
                    username: username.into(),
                    password: password.into(),
                },
            ),
        }
    }

    pub fn is_registered(&self, id: i64) -> bool {
        self.pools.smb.is_registered(id) || self.pools.dav.is_registered(id)
    }

    pub fn forget(&self, id: i64) {
        self.pools.smb.forget(id);
        self.pools.dav.forget(id);
    }

    /// Make sure a pool knows the location, reading its password from the
    /// keychain the first time.
    pub fn connect(&self, saved: &SavedShare<'_>) -> Result<()> {
        if saved.kind != "smb" && saved.kind != "webdav" {
            return Err(NetworkError::InvalidAddress(format!(
                "{} locations are not supported yet",
                saved.kind
            )));
        }
        if self.is_registered(saved.id) {
            return Ok(());
        }
        let password = match saved.credential_ref {
            Some(r) => self.creds.get(r)?.ok_or_else(|| {
                NetworkError::AccessDenied(format!(
                    "the password for {} is missing from the system keychain; remove the location and add it again",
                    saved.name
                ))
            })?,
            None => String::new(),
        };
        let addr = ShareAddr::parse(saved.uri)?;
        self.register(saved.id, addr, saved.username.unwrap_or(""), &password);
        Ok(())
    }

    /// The saved location that contains `target` (the deepest one when
    /// several do) and the path below it.
    pub fn covering(saved: &[SavedShare<'_>], target: &ShareAddr) -> Option<(i64, String)> {
        saved
            .iter()
            .filter(|s| s.kind == target.kind())
            .filter_map(|s| {
                let base = ShareAddr::parse(s.uri).ok()?;
                let relative = base.relative(target)?;
                Some((base.depth(), s.id, relative))
            })
            .max_by_key(|(len, id, _)| (*len, -*id))
            .map(|(_, id, rel)| (id, rel))
    }

    /// The entries of a folder of a connected location.
    pub async fn list(&self, id: i64, relative: &str) -> Result<Vec<Entry>> {
        if self.pools.dav.is_registered(id) {
            self.pools.dav.list(id, relative).await
        } else {
            self.pools.smb.list(id, relative).await
        }
    }

    /// The proxy URL of a file on a share, connecting the saved location
    /// that holds it. `Ok(None)` when no saved location covers it.
    pub fn stream_url(
        &self,
        saved: &[SavedShare<'_>],
        location: &str,
    ) -> Result<Option<(String, String)>> {
        let target = ShareAddr::parse(location)?;
        let Some((id, relative)) = Self::covering(saved, &target) else {
            return Ok(None);
        };
        let share = saved
            .iter()
            .find(|s| s.id == id)
            .expect("covering returns a listed id");
        self.connect(share)?;
        Ok(Some((target.uri(), self.proxy.url(id, &relative))))
    }

    /// Like [`Shares::stream_url`], but a [`Ticket`] for this one file.
    pub fn stream_ticket(
        &self,
        saved: &[SavedShare<'_>],
        location: &str,
    ) -> Result<Option<Ticket>> {
        let target = ShareAddr::parse(location)?;
        let Some((id, relative)) = Self::covering(saved, &target) else {
            return Ok(None);
        };
        let share = saved
            .iter()
            .find(|s| s.id == id)
            .expect("covering returns a listed id");
        self.connect(share)?;
        Ok(Some(self.proxy.ticket(id, &relative)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_both_kinds() {
        let smb = ShareAddr::parse("smb://nas/media").unwrap();
        let dav = ShareAddr::parse("https://nas/dav").unwrap();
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
    fn the_deepest_saved_location_covers_a_file() {
        let saved = [
            SavedShare {
                id: 1,
                name: "all",
                kind: "smb",
                uri: "smb://nas/media",
                username: None,
                credential_ref: None,
            },
            SavedShare {
                id: 2,
                name: "films",
                kind: "smb",
                uri: "smb://nas/media/Movies",
                username: None,
                credential_ref: None,
            },
            SavedShare {
                id: 3,
                name: "dav",
                kind: "webdav",
                uri: "https://nas/media",
                username: None,
                credential_ref: None,
            },
        ];
        let film = ShareAddr::parse("smb://nas/media/Movies/Heat.mkv").unwrap();
        assert_eq!(
            Shares::covering(&saved, &film),
            Some((2, "Heat.mkv".into()))
        );
        let show = ShareAddr::parse("smb://nas/media/TV/a.mkv").unwrap();
        assert_eq!(
            Shares::covering(&saved, &show),
            Some((1, "TV/a.mkv".into()))
        );
        let other = ShareAddr::parse("smb://other/media/a.mkv").unwrap();
        assert_eq!(Shares::covering(&saved, &other), None);
    }
}
