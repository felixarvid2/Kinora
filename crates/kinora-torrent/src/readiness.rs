//! Inspect only a URL that has already been opened. Never resolve a
//! magnet, register demand, or start a session to rank search results.
use super::TorrentService;
use std::sync::atomic::Ordering;

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Readiness {
    pub(super) ready: u32,
    pub(super) total: u32,
    pub(super) seconds: Option<u64>,
}

fn window(
    start: u64,
    remaining: u64,
    piece_size: u64,
    bytes_per_second: u64,
    mut piece: impl FnMut(u32) -> Option<(bool, u64)>,
) -> Option<Readiness> {
    // Match the resume scheduling hint, which starts up to 1 MiB
    // before the estimated scene. Include the whole boundary pieces.
    let first = start.checked_div(piece_size)?;
    let end = start.checked_add(remaining.min(2 * 1024 * 1024).checked_sub(1)?)?;
    let last = end / piece_size;
    let total = u32::try_from(last - first + 1).ok()?;
    if total > 4096 {
        return None;
    }
    let mut ready = 0;
    let mut missing = 0u64;
    for id in first..=last {
        let (have, size) = piece(u32::try_from(id).ok()?)?;
        if have {
            ready += 1;
        } else {
            missing = missing.checked_add(size)?;
        }
    }
    let seconds = if ready == total {
        Some(0)
    } else if bytes_per_second == 0 {
        None
    } else {
        Some(missing.div_ceil(bytes_per_second))
    };
    Some(Readiness {
        ready,
        total,
        seconds,
    })
}

impl TorrentService {
    pub async fn readiness(&self, url: &str) -> Option<Readiness> {
        let inner = self.inner.lock().await.clone()?;
        let entry = {
            let entries = inner.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries
                .iter()
                .find(|(id, e)| inner.entry_url(**id, e) == url)?
                .1
                .clone()
        };
        let handle = entry.torrent;
        let meta = handle.with_metadata(std::sync::Arc::clone).ok()?;
        let file = meta.file_infos.get(entry.file_index)?;
        let offset = entry.scene.load(Ordering::Relaxed);
        let lengths = meta.lengths();
        let speed = handle
            .live()
            .map_or(0, |live| live.down_speed_estimator().bps());
        let api = librqbit::Api::new(inner.session.clone(), None);
        let Ok((have, _)) = api.api_dump_haves(handle.id().into()) else {
            // The initial on-disk verification has no published bitfield yet.
            return Some(Readiness {
                ready: 0,
                total: 0,
                seconds: None,
            });
        };
        window(
            file.offset_in_torrent.checked_add(offset)?,
            file.len.checked_sub(offset)?,
            u64::from(lengths.default_piece_length()),
            speed,
            |id| {
                let piece = lengths.validate_piece_index(id)?;
                Some((
                    *have.get(id as usize)?,
                    u64::from(lengths.piece_length(piece)),
                ))
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_missing_pieces_near_the_scene_contribute_to_wait() {
        let mb = 1024 * 1024;
        // A file in a season pack can start halfway into a piece. The
        // beginning is fully cached but the middle piece here is absent.
        let inspect = |speed| {
            window(45 * mb / 2, 20 * mb, mb, speed, |i| {
                assert!((22..=24).contains(&i));
                Some((i != 23, mb))
            })
        };
        assert_eq!(
            inspect(400_000),
            Some(Readiness {
                ready: 2,
                total: 3,
                seconds: Some(3)
            })
        );
        assert_eq!(inspect(0).unwrap().seconds, None);
        assert_eq!(
            window(0, 2 * mb, mb, 0, |_| Some((true, mb)))
                .unwrap()
                .seconds,
            Some(0)
        );
        assert_eq!(window(0, 1, mb, 1024, |_| None), None);
    }

    #[tokio::test]
    async fn a_status_query_never_opens_a_swarm() {
        let dir = tempfile::tempdir().unwrap();
        let service = TorrentService::new(dir.path().into());
        assert!(service.readiness("magnet:?xt=invalid").await.is_none());
        assert!(service.inner.lock().await.is_none());
    }
}
