//! [`RemoteFs`] over the SMB pool, so the library scanner can walk shares:
//! listings and small reads go through SMB, and ffprobe/ffmpeg read media
//! through the stream proxy. Sources must be registered in the pool first.

use std::sync::Arc;

use kinora_core::remote::{BoxFuture, RemoteEntry, RemoteFs};

use crate::{NetworkError, SmbLocation, SmbPool, StreamProxy};

pub struct SmbFs {
    pool: Arc<SmbPool>,
    proxy: Arc<StreamProxy>,
}

impl SmbFs {
    pub fn new(pool: Arc<SmbPool>, proxy: Arc<StreamProxy>) -> Self {
        Self { pool, proxy }
    }

    fn resolve(&self, uri: &str) -> std::io::Result<(i64, String)> {
        let location = SmbLocation::parse(uri).map_err(io)?;
        self.pool.resolve(&location).ok_or_else(|| {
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

impl RemoteFs for SmbFs {
    fn list<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<Vec<RemoteEntry>>> {
        Box::pin(async move {
            let (id, rel) = self.resolve(uri)?;
            Ok(self
                .pool
                .list(id, &rel)
                .await
                .map_err(io)?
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
            let (id, rel) = self.resolve(uri)?;
            let reader = self.pool.reader(id, &rel).await.map_err(io)?;
            let size = reader.info().size;
            if size > limit {
                let _ = reader.close().await;
                return Err(std::io::Error::other(format!(
                    "{uri} is larger than {limit} bytes"
                )));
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
        })
    }

    fn stream_url<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<String>> {
        Box::pin(async move {
            let (id, rel) = self.resolve(uri)?;
            Ok(self.proxy.url(id, &rel))
        })
    }
}
