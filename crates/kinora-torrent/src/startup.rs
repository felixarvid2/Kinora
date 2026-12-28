//! Share metadata between inspection, preloading and Play, but never share a
//! file choice. Two episodes can have the same source and different files.
use super::*;
use librqbit::{ListOnlyResponse, ManagedTorrent};
use std::collections::{HashSet, VecDeque};
use std::time::Instant;
use tokio::sync::OnceCell;

type Listing = Arc<OnceCell<Metadata>>;

// File eligibility is constant for a given torrent. Selection (including a
// Stremio file index) belongs to one open, never to the shared metadata.
pub(super) struct Metadata {
    pub listed: Arc<ListOnlyResponse>,
    pub videos: Vec<(usize, String, u64)>,
}

impl Metadata {
    pub fn new(listed: ListOnlyResponse) -> Self {
        let videos = listed
            .info
            .iter_file_details()
            .enumerate()
            .filter_map(|(i, file)| {
                let name = file.filename.to_pathbuf().to_string_lossy().into_owned();
                is_video(&name, file.len).then_some((i, name, file.len))
            })
            .collect();
        Self {
            listed: Arc::new(listed),
            videos,
        }
    }
}

// Drop only the per-episode magnet selector. Retain the exact source for
// HTTP URLs (including signed query strings) and distinct tracker sets.
pub(super) fn metadata_source(source: &str) -> std::borrow::Cow<'_, str> {
    if selected_index(source).is_none() {
        return source.into();
    }
    let query = source["magnet:?".len()..]
        .split('&')
        .filter(|part| !part.starts_with("so="))
        .collect::<Vec<_>>()
        .join("&");
    format!("magnet:?{query}").into()
}

#[derive(Default)]
pub(super) struct Startup {
    listings: Mutex<VecDeque<(String, Instant, Listing)>>,
    // A rapid pause/resume can overlap a cancelled read's cleanup.
    background: tokio::sync::Mutex<()>,
    // Synchronize turning a speculative download into playback with pausing it.
    promotion: tokio::sync::Mutex<()>,
}

impl Startup {
    pub(super) fn listing(&self, source: &str) -> Listing {
        let mut cache = self.listings.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|(_, at, _)| at.elapsed() < Duration::from_secs(180));
        if let Some((_, _, cell)) = cache.iter().find(|(key, _, _)| key == source) {
            return cell.clone();
        }
        if cache.len() >= 6 {
            cache.pop_front();
        }
        let cell = Arc::new(OnceCell::new());
        cache.push_back((source.to_owned(), Instant::now(), cell.clone()));
        cell
    }
}

// Active rqbit readers receive piece priority. On resume the player already
// requests the header, so place a reader near the saved time instead.
// Keep a second reader near the end for indexes (e.g. MP4 moov).
// Peers transfer whole pieces and may read ahead of both targets.
pub(super) async fn prime(
    torrent: Arc<ManagedTorrent>,
    index: usize,
    offset: Option<u64>,
) -> anyhow::Result<()> {
    let mut head = torrent.clone().stream(index).await?;
    if let Some(pos) = offset {
        head.seek(std::io::SeekFrom::Start(pos)).await?;
    }
    let size = head.len();
    let first = async {
        let mut head = head.take(2 * 1024 * 1024);
        tokio::io::copy(&mut head, &mut tokio::io::sink()).await?;
        Ok::<_, anyhow::Error>(())
    };
    let last = async {
        if size > 2 * 1024 * 1024 {
            let mut end = torrent.stream(index).await?;
            end.seek(std::io::SeekFrom::End(-131072)).await?;
            tokio::io::copy(&mut end, &mut tokio::io::sink()).await?;
        }
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(first, last)?;
    Ok(())
}

// rqbit reads ahead 32 MiB for each open reader. On a metered connection
// prepare the seek index at the tail instead. Bound its entire read-ahead
// window, including both boundary pieces shared with adjacent episodes.
fn metered_start(offset: u64, length: u64, piece: u64, limit: u64) -> Option<u64> {
    let count = limit.checked_div(piece)?;
    if count == 0 || length == 0 {
        return None;
    }
    let end = offset.checked_add(length)?.div_ceil(piece);
    Some(
        end.saturating_sub(count)
            .checked_mul(piece)?
            .saturating_sub(offset),
    )
}

async fn prepare(
    torrent: Arc<ManagedTorrent>,
    index: usize,
    tail: Option<u64>,
) -> anyhow::Result<()> {
    let Some(offset) = tail else {
        return prime(torrent, index, None).await;
    };
    let mut reader = torrent.clone().stream(index).await?;
    reader.seek(std::io::SeekFrom::Start(offset)).await?;
    // rqbit reconnects idle peers *before* registering its first reader.
    // With no files selected a fast peer can be marked idle in that gap.
    // Reopen the same window with the original reader still registered.
    let mut first = [0; 1];
    if let Ok(result) = tokio::time::timeout(Duration::from_secs(1), reader.read(&mut first)).await
    {
        result?;
    } else {
        let mut retry = torrent.stream(index).await?;
        retry.seek(std::io::SeekFrom::Start(offset)).await?;
        reader = retry;
    }
    tokio::io::copy(&mut reader, &mut tokio::io::sink()).await?;
    Ok(())
}

#[test]
fn metered_reads_include_only_whole_pieces_within_budget() {
    assert_eq!(metered_start(30, 200, 64, 128), Some(98));
    assert_eq!(metered_start(30, 40, 64, 128), Some(0));
    assert_eq!(metered_start(30, 200, 64, 63), None);
    assert_eq!(metered_start(0, 100, 0, 100), None);
}

impl TorrentService {
    // Hold promotion through registration of a playback URL. Retiring the
    // last old URL must never pause a handle between unpause and registration.
    pub(super) async fn start<'a>(
        &'a self,
        session: &Arc<Session>,
        request: &TorrentRequest,
        listed: &ListOnlyResponse,
        play: Option<usize>,
    ) -> Result<(Arc<ManagedTorrent>, tokio::sync::MutexGuard<'a, ()>), TorrentError> {
        let error = |e: anyhow::Error| TorrentError::Add(format!("{e:#}"));
        // A preloaded or previously played torrent already has a verified
        // identity and a handle. Avoid parsing the torrent a second time.
        let handle = if let Some(handle) = session.get(listed.info_hash.into()) {
            handle
        } else {
            // Metadata cached on disk deliberately excludes tracker URLs. Restore
            // only those from the magnet the user is currently opening.
            let trackers = librqbit::Magnet::parse(request.source.trim())
                .ok()
                .filter(|_| listed.seen_peers.is_empty() && !listed.info.info().private)
                .map(|m| m.trackers);
            // Two unrelated torrents may both call their video "episode.mp4".
            // A speculative write must never touch the file being watched.
            let folder = format!("preload-{}", listed.info_hash.as_string());
            let sub_folder = (play.is_none()
                || tokio::fs::try_exists(self.cache_dir.join(&folder))
                    .await
                    .unwrap_or(false))
            .then_some(folder);
            let response = session
                .add_torrent(
                    AddTorrent::from_bytes(listed.torrent_bytes.clone()),
                    Some(AddTorrentOptions {
                        // With no selection rqbit downloads only for active readers.
                        only_files: Some(play.into_iter().collect()),
                        initial_peers: Some(listed.seen_peers.clone()),
                        trackers,
                        sub_folder,
                        overwrite: true,
                        ..Default::default()
                    }),
                )
                .await
                .map_err(error)?;
            match response {
                AddTorrentResponse::Added(_, handle) => {
                    return Ok((handle, self.startup.promotion.lock().await));
                }
                // Two concurrent opens can both miss the lookup above.
                AddTorrentResponse::AlreadyManaged(_, handle) => handle,
                AddTorrentResponse::ListOnly(_) => {
                    return Err(TorrentError::Add("the torrent returned no handle".into()));
                }
            }
        };
        // Reopening the same file can also use verified early reads.
        if let Some(index) = play {
            let guard = self.startup.promotion.lock().await;
            if handle.only_files().as_deref() == Some(&[index][..])
                && handle
                    .with_state(|s| matches!(s, librqbit::ManagedTorrentState::Initializing(_)))
            {
                return Ok((handle, guard));
            }
        }
        handle.wait_until_initialized().await.map_err(error)?;
        let guard = self.startup.promotion.lock().await;
        if let Some(index) = play
            && handle.only_files().as_deref() != Some(&[index][..])
        {
            session
                .update_only_files(&handle, &HashSet::from([index]))
                .await
                .map_err(error)?;
        }
        if handle.is_paused() {
            session.unpause(&handle).await.map_err(error)?;
        }
        Ok((handle, guard))
    }

    /// After server LOAD, stop scheduling the whole video on the phone.
    /// Keep range readers and verified pieces available for instant fallback.
    pub async fn set_cast_offloaded(&self, url: &str, offloaded: bool) {
        let Some(inner) = self.inner.lock().await.clone() else {
            return;
        };
        let _guard = self.startup.promotion.lock().await;
        let (handle, index) = {
            let entries = inner.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some((id, entry)) = entries
                .iter()
                .find(|(id, e)| inner.entry_url(**id, e) == url)
            else {
                return;
            };
            // Don't change another playback's selection in the same pack.
            if entries
                .iter()
                .any(|(i, e)| i != id && Arc::ptr_eq(&entry.torrent, &e.torrent))
            {
                return;
            }
            (entry.torrent.clone(), entry.file_index)
        };
        let selection = if offloaded {
            HashSet::new()
        } else {
            HashSet::from([index])
        };
        let _ = inner.session.update_only_files(&handle, &selection).await;
    }

    /// Retire a replaced playback URL. Offline downloads use another session.
    /// Keep verified pieces and the handle available for a later resume.
    pub async fn retire(&self, url: &str) {
        let Some(inner) = self.inner.lock().await.clone() else {
            return;
        };
        let prefix = format!("http://{}/t/{}/", inner.addr, inner.secret);
        let Some(id) = url
            .strip_prefix(&prefix)
            .and_then(|path| path.split_once('/'))
            .and_then(|(id, _)| id.parse::<u64>().ok())
        else {
            return;
        };
        let removed = {
            let mut entries = inner.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = entries.get(&id) else {
                return;
            };
            if url
                != format!(
                    "{prefix}{id}/{}/{}",
                    entry.file_index,
                    percent_encode(&entry.filename)
                )
            {
                return;
            }
            entries.remove(&id)
        };
        let Some(entry) = removed else { return };
        entry.prime.abort();
        let handle = entry.torrent;
        if handle.wait_until_initialized().await.is_err() {
            return;
        }
        // Run in the cleanup task, apart from the new playback path. A
        // speculative read might still need the old season pack.
        let _background = self.startup.background.lock().await;
        let _guard = self.startup.promotion.lock().await;
        let in_use = inner
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|e| Arc::ptr_eq(&e.torrent, &handle));
        if !in_use && !handle.is_paused() {
            // A later preload may unpause this pack. Don't restart the old
            // episode's full download along with that bounded read.
            let _ = inner
                .session
                .update_only_files(&handle, &HashSet::new())
                .await;
            let _ = inner.session.pause(&handle).await;
        }
    }

    /// Never change the current file selection when preparing a season pack.
    /// No playback URL, queue entry or watch history is created.
    pub async fn preload(
        &self,
        request: &TorrentRequest,
        cancelled: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<(), TorrentError> {
        self.preload_with_limit(request, cancelled, None).await
    }

    pub async fn preload_with_limit(
        &self,
        request: &TorrentRequest,
        cancelled: tokio::sync::oneshot::Receiver<()>,
        budget_mib: Option<u32>,
    ) -> Result<(), TorrentError> {
        if budget_mib == Some(0) {
            return Ok(());
        }
        let limit = u64::from(budget_mib.unwrap_or(8).min(8)) * 1024 * 1024;
        tokio::pin!(cancelled);
        let _slot = tokio::select! {
            biased;
            _ = &mut cancelled => return Ok(()),
            slot = self.startup.background.lock() => slot,
        };
        let inner = self.inner().await?;
        let (listed, (index, _, _)) = tokio::select! {
            biased;
            _ = &mut cancelled => return Ok(()),
            result = Self::list(&inner.session, request, Some(self)) => result?,
        };
        let tail = if budget_mib.is_some() {
            let Some(file) = listed.info.iter_file_details_ext().nth(index) else {
                return Ok(());
            };
            let piece = u64::from(listed.info.info().piece_length);
            let Some(start) = metered_start(file.offset, file.details.len, piece, limit) else {
                return Ok(());
            };
            Some(start)
        } else {
            None
        };
        let (handle, _) = self.start(&inner.session, request, &listed, None).await?;
        // Pausing rqbit during its initial disk check can leave subsequent
        // readers waiting forever. No files are selected by a new preload.
        handle
            .wait_until_initialized()
            .await
            .map_err(|e| TorrentError::Add(format!("{e:#}")))?;
        let budget = async {
            // If one slow piece stalls the read, stop other read-ahead too.
            let downloaded = || handle.live().map_or(0, |live| live.get_downloaded_bytes());
            let start = downloaded();
            while downloaded().saturating_sub(start) < limit {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::select! {
            biased;
            _ = &mut cancelled => {},
            _ = budget => {},
            _ = tokio::time::timeout(Duration::from_secs(15), prepare(handle.clone(), index, tail)) => {},
        }
        let _guard = self.startup.promotion.lock().await;
        if handle.only_files().is_some_and(|ids| ids.is_empty()) && !handle.is_paused() {
            let _ = inner.session.pause(&handle).await;
        }
        Ok(())
    }
}
