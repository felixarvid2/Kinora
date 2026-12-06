//! [`RemoteFs`] over the SMB and WebDAV pools, so the library scanner can
//! walk shares: listings and small reads go to the share, and ffprobe and
//! ffmpeg read media through the stream proxy. Sources must be registered
//! in their pool first.

use std::sync::Arc;

use kinora_core::remote::{BoxFuture, RemoteEntry, RemoteFs};

use crate::dav::DavLocation;
use crate::proxy::Pools;
use crate::{Entry, NetworkError, SmbLocation, StreamProxy};

pub struct NetworkFs {
    pools: Pools,
    proxy: Arc<StreamProxy>,
}

/// Which pool a location belongs to.
enum Kind {
    Smb,
    Dav,
}

impl NetworkFs {
    pub fn new(pools: Pools, proxy: Arc<StreamProxy>) -> Self {
        Self { pools, proxy }
    }

    fn resolve(&self, uri: &str) -> std::io::Result<(Kind, i64, String)> {
        let found = if crate::is_dav_address(uri) {
            let l = DavLocation::parse(uri).map_err(io)?;
            self.pools
                .dav
                .resolve(&l)
                .map(|(id, rel)| (Kind::Dav, id, rel))
        } else {
            let l = SmbLocation::parse(uri).map_err(io)?;
            self.pools
                .smb
                .resolve(&l)
                .map(|(id, rel)| (Kind::Smb, id, rel))
        };
        found.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{uri} is not inside a saved network location"),
            )
        })
    }
}

fn io(e: NetworkError) -> std::io::Error {
    use std::io::ErrorKind as K;
    let kind = match &e {
        NetworkError::NotFound(_) => K::NotFound,
        NetworkError::AuthFailed | NetworkError::AccessDenied(_) => K::PermissionDenied,
        NetworkError::InvalidAddress(_) => K::InvalidInput,
        NetworkError::Unreachable(_) => K::NotConnected,
        NetworkError::Io(io) => io.kind(),
        _ => K::Other,
    };
    std::io::Error::new(kind, e.to_string())
}

impl RemoteFs for NetworkFs {
    fn list<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<Vec<RemoteEntry>>> {
        Box::pin(async move {
            let (kind, id, rel) = self.resolve(uri)?;
            let entries: Vec<Entry> = match kind {
                Kind::Smb => self.pools.smb.list(id, &rel).await,
                Kind::Dav => self.pools.dav.list(id, &rel).await,
            }
            .map_err(io)?;
            Ok(entries
                .into_iter()
                .map(|e| RemoteEntry {
                    name: e.name,
                    is_dir: e.is_dir,
                    size: e.size,
                    modified: e.modified,
                })
                .collect())
        })
    }

    fn read<'a>(&'a self, uri: &'a str, limit: u64) -> BoxFuture<'a, std::io::Result<Vec<u8>>> {
        Box::pin(async move {
            let (kind, id, rel) = self.resolve(uri)?;
            let too_large = || std::io::Error::other(format!("{uri} is larger than {limit} bytes"));
            match kind {
                Kind::Smb => {
                    let reader = self.pools.smb.reader(id, &rel).await.map_err(io)?;
                    let size = reader.info().size;
                    if size > limit {
                        let _ = reader.close().await;
                        return Err(too_large());
                    }
                    let mut out = Vec::with_capacity(size as usize);
                    while (out.len() as u64) < size {
                        let chunk = reader
                            .read_at(out.len() as u64, (size - out.len() as u64).min(1 << 20))
                            .await
                            .map_err(|e| io(e.into()))?;
                        if chunk.is_empty() {
                            break;
                        }
                        out.extend_from_slice(&chunk);
                    }
                    let _ = reader.close().await;
                    Ok(out)
                }
                Kind::Dav => {
                    let reader = self.pools.dav.reader(id, &rel).await.map_err(io)?;
                    if reader.size() > limit {
                        return Err(too_large());
                    }
                    reader.read_at(0, reader.size()).await.map_err(io)
                }
            }
        })
    }

    fn stream_url<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<String>> {
        Box::pin(async move {
            let (_, id, rel) = self.resolve(uri)?;
            Ok(self.proxy.url(id, &rel))
        })
    }
}
