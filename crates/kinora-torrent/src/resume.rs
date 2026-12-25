//! rqbit normally gates readers on checking the entire torrent after restart.
//! Check just the pieces the player requests while that scan runs.
use librqbit::{ManagedTorrent, ManagedTorrentState, TorrentMetadata};
use librqbit_sha1_wrapper::{ISha1, Sha1};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use tokio::{io::AsyncWriteExt, net::TcpStream, sync::Semaphore};

/// Aim a little before the expected time to include a preceding keyframe.
/// mpv always seeks by timestamp using the container's actual index.
pub(super) fn estimate(size: u64, progress: Option<(i64, i64)>) -> Option<u64> {
    let (position, duration) = progress?;
    if position <= 0 || position >= duration {
        return None;
    }
    let pos = (u128::from(size) * position as u128 / duration as u128) as u64;
    let offset = pos.saturating_sub(1024 * 1024);
    (offset >= 2 * 1024 * 1024).then_some(offset)
}

/// Returns the first byte still needed from rqbit. Never trust a sparse file's
/// length as evidence of a complete download.
pub(super) async fn serve_cached(
    sock: &mut TcpStream,
    torrent: &Arc<ManagedTorrent>,
    index: usize,
    mut start: u64,
    end: u64,
) -> std::io::Result<u64> {
    static READERS: Semaphore = Semaphore::const_new(2);
    while start <= end && torrent.with_state(|s| matches!(s, ManagedTorrentState::Initializing(_)))
    {
        let Ok(_permit) = READERS.try_acquire() else {
            break;
        };
        let Ok(meta) = torrent.with_metadata(Arc::clone) else {
            break;
        };
        let folder = torrent.output_folder().to_owned();
        let Ok(Some((data, skip))) =
            tokio::task::spawn_blocking(move || read_piece(&meta, &folder, index, start)).await
        else {
            break;
        };
        let n = (end - start + 1).min((data.len() - skip) as u64) as usize;
        sock.write_all(&data[skip..skip + n]).await?;
        start += n as u64;
    }
    Ok(start)
}

pub(super) fn read_piece(
    meta: &TorrentMetadata,
    folder: &Path,
    index: usize,
    start: u64,
) -> Option<(Vec<u8>, usize)> {
    let file = meta.file_infos.get(index)?;
    if start >= file.len {
        return None;
    }
    let absolute = file.offset_in_torrent.checked_add(start)?;
    let lengths = meta.lengths();
    let number = u32::try_from(absolute / u64::from(lengths.default_piece_length())).ok()?;
    let piece = lengths.validate_piece_index(number)?;
    let begin = lengths.piece_offset(piece);
    let len = lengths.piece_length(piece) as usize;
    if len > 8 * 1024 * 1024 {
        return None;
    }

    // One piece can straddle two episodes and include zero padding.
    let root = folder.canonicalize().ok()?;
    let mut data = vec![0u8; len];
    let mut rest = data.as_mut_slice();
    let mut pos = begin;
    let first = meta
        .file_infos
        .partition_point(|f| f.offset_in_torrent + f.len <= begin);
    for f in &meta.file_infos[first..] {
        let offset = pos.checked_sub(f.offset_in_torrent)?;
        let n = f.len.checked_sub(offset)?.min(rest.len() as u64) as usize;
        if n == 0 {
            continue;
        }
        if !f.attrs.padding {
            let path = root.join(&f.relative_filename).canonicalize().ok()?;
            if !path.starts_with(&root) || !path.is_file() {
                return None;
            }
            let mut src = std::fs::File::open(path).ok()?;
            src.seek(SeekFrom::Start(offset)).ok()?;
            src.read_exact(&mut rest[..n]).ok()?;
        }
        pos += n as u64;
        rest = &mut rest[n..];
        if rest.is_empty() {
            break;
        }
    }
    if !rest.is_empty() {
        return None;
    }
    let mut hash = Sha1::new();
    hash.update(&data);
    if meta.info.info().compare_hash(number, hash.finish()) != Some(true) {
        return None;
    }
    Some((data, (absolute - begin) as usize))
}
