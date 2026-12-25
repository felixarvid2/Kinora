//! Older resume points contain a now expired loopback address. Only look in
//! the local cache, never connect to the port (it may belong to another app).
use std::path::{Component, Path, PathBuf};

use super::TorrentService;

impl TorrentService {
    pub async fn cached_video(&self, location: &str) -> Option<PathBuf> {
        self.cached_video_named(cached_name(location)?).await
    }

    /// The relative torrent filename saved with newer catalogue cards.
    pub async fn cached_video_named(&self, name: PathBuf) -> Option<PathBuf> {
        if name.as_os_str().is_empty()
            || !name.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return None;
        }
        let cache = self.cache_dir.clone();
        tokio::task::spawn_blocking(move || resolve(&cache, &name))
            .await
            .ok()?
    }
}

fn cached_name(location: &str) -> Option<PathBuf> {
    let (port, rest) = location
        .strip_prefix("http://127.0.0.1:")?
        .split_once("/t/")?;
    port.parse::<u16>().ok()?;
    let mut parts = rest.split('/');
    let secret = parts.next()?;
    if secret.len() != 32 || !secret.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    parts.next()?.parse::<u64>().ok()?;
    parts.next()?.parse::<usize>().ok()?;
    let raw = parts.next()?;
    if raw.is_empty() || parts.next().is_some() {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    Some(PathBuf::from(decoded.as_ref()))
}

fn resolve(cache: &Path, name: &Path) -> Option<PathBuf> {
    let root = cache.canonicalize().ok()?;
    // librqbit adds one enclosing directory for multi-file torrents. The URL
    // doesn't specify that directory, so skip ambiguous matches.
    let mut found = None;
    let folders = root
        .read_dir()
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_type().ok()?.is_dir().then(|| entry.path()));
    for dir in std::iter::once(root.clone()).chain(folders) {
        let Ok(file) = dir.join(name).canonicalize() else {
            continue;
        };
        if file.starts_with(&root) && file.is_file() {
            if found.is_some() {
                return None;
            }
            found = Some(file);
        }
    }
    found
}

// A cold restart should not require peers to rediscover the file list.
// Keep only the original bencoded info dictionary. Top-level fields such as
// tracker URLs can contain passkeys. A cache miss falls back to the magnet.
const MAX_INFO: usize = 8 * 1024 * 1024;

impl TorrentService {
    pub(super) async fn cache_metadata(cache: &Path, hash: &str, torrent: &[u8]) {
        let Ok(parsed) = librqbit::torrent_from_bytes(torrent) else {
            return;
        };
        let info: &[u8] = parsed.info.raw_bytes.as_ref();
        if parsed.info.data.private || info.len() > MAX_INFO {
            return;
        }
        let dir = cache.join(".metadata");
        if tokio::fs::create_dir_all(&dir).await.is_ok() {
            let _ = tokio::fs::write(dir.join(hash), info).await;
        }
    }

    pub(super) async fn load_metadata(&self, hash: &str) -> Option<Vec<u8>> {
        use tokio::io::AsyncReadExt;
        // The caller has validated the 40 hex digits.
        let path = self
            .cache_dir
            .join(".metadata")
            .join(hash.to_ascii_lowercase());
        let mut bytes = b"d4:info".to_vec();
        let file = tokio::fs::File::open(path).await.ok()?;
        let n = file
            .take((MAX_INFO + 1) as u64)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if n > MAX_INFO {
            return None;
        }
        bytes.push(b'e');
        let parsed = librqbit::torrent_from_bytes(&bytes).ok()?;
        if parsed.info.data.private
            || parsed.info.raw_bytes.as_ref().len() != n
            || !parsed.info_hash.as_string().eq_ignore_ascii_case(hash)
        {
            return None;
        }
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn uses_only_unambiguous_cached_torrent_files_after_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let service = TorrentService::new(tmp.path().to_owned());
        let url = format!("http://127.0.0.1:3210/t/{}/1/0/", "a".repeat(32));
        let location = format!("{url}S1%2FEpisode%201.mkv");
        let file = tmp.path().join("Show/S1/Episode 1.mkv");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, []).unwrap();
        assert_eq!(
            service.cached_video(&location).await,
            Some(file.canonicalize().unwrap())
        );
        assert!(
            service
                .cached_video(&format!("{url}..%2Fsecret.mkv"))
                .await
                .is_none()
        );
        assert!(
            service
                .cached_video(&location.replace("127.0.0.1", "example.com"))
                .await
                .is_none()
        );
        assert_eq!(
            service.cached_video_named("S1/Episode 1.mkv".into()).await,
            Some(file.canonicalize().unwrap())
        );
        assert!(service.cached_video_named(file).await.is_none());
        std::fs::create_dir_all(tmp.path().join("Other/S1")).unwrap();
        std::fs::write(tmp.path().join("Other/S1/Episode 1.mkv"), []).unwrap();
        assert!(service.cached_video(&location).await.is_none());
        assert!(service.inner.lock().await.is_none());
    }
    #[tokio::test]
    async fn metadata_survives_restart_without_tracker_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let service = TorrentService::new(dir.path().into());
        let bytes = b"d8:announce14:https://secret4:infod6:lengthi60000e4:name5:a.mkv12:piece lengthi65536e6:pieces20:12345678901234567890ee";
        let hash = librqbit::torrent_from_bytes(bytes)
            .unwrap()
            .info_hash
            .as_string();
        TorrentService::cache_metadata(&service.cache_dir, &hash, bytes).await;
        drop(service);
        let reopened = TorrentService::new(dir.path().into());
        let clean = reopened.load_metadata(&hash).await.unwrap();
        let parsed = librqbit::torrent_from_bytes(&clean).unwrap();
        assert_eq!(parsed.info_hash.as_string(), hash);
        assert!(parsed.announce.is_none());

        // Recreate the rqbit session with no way to fetch metadata online.
        let session = librqbit::Session::new_with_opts(
            dir.path().into(),
            librqbit::SessionOptions {
                dht: None,
                disable_trackers: true,
                disable_local_service_discovery: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let request = crate::TorrentRequest {
            source: hash.clone(),
            filename: Some("a.mkv".into()),
            season: None,
            episode: None,
        };
        let (listed, (_, name, length)) = TorrentService::list(&session, &request, Some(&reopened))
            .await
            .unwrap();
        assert_eq!(listed.info_hash.as_string(), hash);
        assert_eq!((name.as_str(), length), ("a.mkv", 60000));
        // An ordinary magnet (not only a resume hash) should hit the same cache.
        let magnet = crate::TorrentRequest {
            source: format!("magnet:?xt=urn:btih:{hash}&dn=test"),
            ..request
        };
        let (listed, _) = TorrentService::list(&session, &magnet, Some(&reopened))
            .await
            .unwrap();
        assert_eq!(listed.info_hash.as_string(), hash);
        session.cancellation_token().cancel();

        let path = dir.path().join(".metadata").join(&hash);
        tokio::fs::write(path, b"truncated").await.unwrap();
        assert!(reopened.load_metadata(&hash).await.is_none());
    }
}
