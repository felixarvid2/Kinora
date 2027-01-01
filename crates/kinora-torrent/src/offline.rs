//! Download in a private folder so pausing a job also stops its peer traffic,
//! and playing a different episode in the same torrent cannot change the job.
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, Session};

use super::{TorrentError, TorrentRequest, TorrentService};

impl TorrentService {
    /// Return the verified file for the caller to move into its library.
    /// On resume librqbit rechecks the pieces already in the staging folder.
    pub async fn download<F, R>(
        request: &TorrentRequest,
        folder: &Path,
        max_bytes: Option<u64>,
        progress: impl Fn(u64, u64) -> F,
    ) -> Result<PathBuf, TorrentError>
    where
        F: Future<Output = R>,
    {
        let failed = || TorrentError::Stream("torrent download failed".into());
        tokio::fs::create_dir_all(folder)
            .await
            .map_err(|_| failed())?;
        let session = Session::new_with_opts(folder.to_owned(), Self::session_options())
            .await
            .map_err(|_| failed())?;
        let _cancel = session.cancellation_token().clone().drop_guard();
        let (listed, (index, filename, size)) = Self::list(&session, request, None).await?;
        if max_bytes.is_some_and(|max| size > max) {
            return Err(TorrentError::Stream("travel storage limit".into()));
        }
        let path = Path::new(&filename);
        if !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(TorrentError::Invalid);
        }
        let response = session
            .add_torrent(
                AddTorrent::from_bytes(listed.torrent_bytes.clone()),
                Some(AddTorrentOptions {
                    output_folder: Some(folder.to_str().ok_or(TorrentError::Invalid)?.to_owned()),
                    only_files: Some(vec![index]),
                    initial_peers: Some(listed.seen_peers.clone()),
                    overwrite: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|_| failed())?;
        let AddTorrentResponse::Added(_, torrent) = response else {
            return Err(failed());
        };
        loop {
            let stats = torrent.stats();
            if stats.error.is_some() {
                return Err(failed());
            }
            if let Some(&received) = stats.file_progress.get(index) {
                progress(received, size).await;
                if stats.finished && received == size {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        session.pause(&torrent).await.map_err(|_| failed())?;
        let file = folder.join(path);
        if tokio::fs::metadata(&file)
            .await
            .map_err(|_| failed())?
            .len()
            != size
        {
            return Err(failed());
        }
        Ok(file)
    }
}
