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
}
