//! Transfer the exact public file selection without forwarding a magnet,
//! tracker passkeys, web seeds, peer addresses or a local filesystem path.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const MAX_INFO: usize = 4 * 1024 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastTorrent {
    hash: String,
    index: usize,
    info: String,
}

impl Inner {
    pub(super) fn entry_url(&self, id: u64, e: &Entry) -> String {
        format!(
            "http://{}/t/{}/{}/{}/{}",
            self.addr,
            self.secret,
            id,
            e.file_index,
            percent_encode(&e.filename)
        )
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

impl TorrentService {
    async fn public_entry(&self, url: &str) -> Option<Entry> {
        let inner = self.inner.lock().await.clone()?;
        let entries = inner.entries.lock().unwrap_or_else(|e| e.into_inner());
        let (_, entry) = entries
            .iter()
            .find(|(id, e)| inner.entry_url(**id, e) == url)?;
        entry
            .torrent
            .with_metadata(|m| !m.info.info().private && m.info_bytes.len() <= MAX_INFO)
            .ok()?
            .then(|| entry.clone())
    }

    pub async fn can_cast(&self, url: &str) -> bool {
        self.public_entry(url).await.is_some()
    }

    pub async fn cast_source(&self, url: &str) -> Option<CastTorrent> {
        let entry = self.public_entry(url).await?;
        let info = entry.torrent.with_metadata(|m| m.info_bytes.clone()).ok()?;
        Some(CastTorrent {
            hash: entry.torrent.info_hash().as_string(),
            index: entry.file_index,
            info: STANDARD.encode(info),
        })
    }
}

impl CastTorrent {
    // Rebuild only the info dictionary. Check its exact boundaries before
    // allowing rqbit to use it, including on malformed or nested input.
    fn checked(&self) -> Result<Vec<u8>, TorrentError> {
        let info = STANDARD
            .decode(&self.info)
            .map_err(|_| TorrentError::Invalid)?;
        if info.len() > MAX_INFO {
            return Err(TorrentError::Invalid);
        }
        let mut bytes = b"d4:info".to_vec();
        bytes.extend_from_slice(&info);
        bytes.push(b'e');
        let parsed = librqbit::torrent_from_bytes(&bytes).map_err(|_| TorrentError::Invalid)?;
        if parsed.info.data.private
            || parsed.info.raw_bytes.as_ref() != info.as_slice()
            || parsed.info_hash.as_string() != self.hash
        {
            return Err(TorrentError::Invalid);
        }
        let torrent = parsed
            .info
            .data
            .validate()
            .map_err(|_| TorrentError::Invalid)?;
        if torrent.iter_file_lengths().count() > 4096
            || torrent.iter_file_lengths().map(u128::from).sum::<u128>() > 512 * 1024 * 1024 * 1024
        {
            return Err(TorrentError::Invalid);
        }
        let file = torrent
            .iter_file_details()
            .nth(self.index)
            .ok_or(TorrentError::Invalid)?;
        if file.len > 128 * 1024 * 1024 * 1024
            || !is_video(&file.filename.to_pathbuf().to_string_lossy(), file.len)
        {
            return Err(TorrentError::NoVideo);
        }
        Ok(bytes)
    }

    /// Pieces are kept below `cache` until the stream is dropped. Do not use
    /// the system's temporary folder: on a Raspberry Pi it is in memory, where
    /// a whole film does not fit.
    pub async fn open(
        self,
        cache: &std::path::Path,
        progress: Option<(i64, i64)>,
    ) -> Result<CastStream, TorrentError> {
        self.open_inner(cache, progress, None).await
    }

    pub(super) async fn open_inner(
        self,
        cache: &std::path::Path,
        progress: Option<(i64, i64)>,
        test_seed: Option<SocketAddr>,
    ) -> Result<CastStream, TorrentError> {
        let bytes = self.checked()?;
        std::fs::create_dir_all(cache).map_err(|_| TorrentError::Invalid)?;
        let dir = tempfile::Builder::new()
            .prefix("kinora-cast-")
            .tempdir_in(cache)
            .map_err(|_| TorrentError::Invalid)?;
        let mut service = TorrentService::new(dir.path().to_owned());
        service.cast_only = true;
        let mut cast = CastStream {
            url: String::new(),
            resources: Some((service, dir)),
        };
        let service = &cast.resources.as_ref().unwrap().0;
        let inner = service.inner().await?;
        let AddTorrentResponse::ListOnly(mut listed) = inner
            .session
            .add_torrent(
                AddTorrent::from_bytes(bytes),
                Some(AddTorrentOptions {
                    list_only: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|_| TorrentError::Invalid)?
        else {
            return Err(TorrentError::Invalid);
        };
        listed.seen_peers.extend(test_seed);
        let source = format!("magnet:?xt=urn:btih:{}", self.hash);
        service
            .startup
            .listing(&source)
            .set(startup::Metadata::new(listed))
            .map_err(|_| TorrentError::Invalid)?;
        let request = TorrentRequest {
            source: format!("{source}&so={}", self.index),
            filename: None,
            season: None,
            episode: None,
        };
        let opened = service.open_at(&request, progress).await?;
        if opened.info_hash.as_deref() != Some(&self.hash) {
            return Err(TorrentError::Invalid);
        }
        cast.url = opened.url;
        Ok(cast)
    }
}

/// One isolated, demand-driven reader per grant. Stop the swarm even if
/// opening is cancelled, then remove the temporary pieces.
pub struct CastStream {
    url: String,
    resources: Option<(TorrentService, tempfile::TempDir)>,
}
impl CastStream {
    pub fn url(&self) -> &str {
        &self.url
    }
}
impl Drop for CastStream {
    fn drop(&mut self) {
        let Some((service, dir)) = self.resources.take() else {
            return;
        };
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Some(inner) = service.inner.into_inner() {
                    for entry in inner
                        .entries
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .values()
                    {
                        entry.retired.send_replace(true);
                        entry.prime.abort();
                    }
                    inner.session.stop().await;
                }
                let _ = tokio::task::spawn_blocking(move || dir.close()).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source(private: bool) -> CastTorrent {
        let mut info=b"d6:lengthi65536e4:name8:test.mp412:piece lengthi65536e6:pieces20:00000000000000000000".to_vec();
        if private {
            info.extend_from_slice(b"7:privatei1e");
        }
        info.push(b'e');
        let mut bytes = b"d4:info".to_vec();
        bytes.extend_from_slice(&info);
        bytes.push(b'e');
        let hash = librqbit::torrent_from_bytes(&bytes)
            .unwrap()
            .info_hash
            .as_string();
        CastTorrent {
            hash,
            index: 0,
            info: STANDARD.encode(info),
        }
    }
    #[test]
    fn exact_public_file_only() {
        let mut torrent = source(false);
        assert!(torrent.checked().is_ok());
        torrent.index = 1;
        assert!(torrent.checked().is_err());
        torrent.index = 0;
        torrent.hash = "0".repeat(40);
        assert!(torrent.checked().is_err());
        assert!(source(true).checked().is_err());
        let mut injected = source(false);
        let mut bytes = STANDARD.decode(&injected.info).unwrap();
        bytes.extend_from_slice(b"8:url-list4:test");
        injected.info = STANDARD.encode(bytes);
        assert!(injected.checked().is_err());
    }
}
