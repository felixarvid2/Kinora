//! Advertise a fixed movie rather than the encoder's growing live window.
//! Only the relevant parts are actually produced.

use std::{fmt::Write, path::Path, time::Duration};

use anyhow::{Result, ensure};
use tokio::{fs, time::timeout};

use crate::transcode::INDEX;

pub const PART: f64 = 2.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Vod {
    length: f64,
    pub first_parts: usize,
}

impl Vod {
    pub fn new(duration: Option<f64>, offset: f64) -> Option<Self> {
        // Bound both the playlist allocation and the six-digit part namespace.
        let length = duration? - offset;
        if !(length > 0. && length <= 86400.) {
            return None;
        }
        Some(Self {
            length,
            first_parts: 1,
        })
    }

    pub fn contains(self, id: usize) -> bool {
        id == 0 || (id >= self.first_parts && id < self.count())
    }

    pub fn index_at(self, seconds: f64) -> Option<usize> {
        if !(0.0..self.length).contains(&seconds) {
            return None;
        }
        let id = ((seconds / PART) as usize).min(self.count() - 1);
        Some(if id < self.first_parts { 0 } else { id })
    }

    /// Confirm a jump made with the TV remote using both its HLS clock
    /// and the fragment it requested. Neither signal is sufficient alone.
    pub fn requested_time(
        self,
        offset: f64,
        current: f64,
        time: f64,
        requested: usize,
    ) -> Option<f64> {
        let expected = self.index_at(time)?;
        let target = offset + time;
        (time >= 0.75 && (target - current).abs() >= 4. && requested.abs_diff(expected) <= 1)
            .then_some(target)
    }

    pub fn count(self) -> usize {
        // Container duration can include a final partial audio packet.
        ((self.length - 0.25) / PART).ceil().max(1.) as usize
    }

    /// Include the preceding keyframe in the first fMP4 resource, even
    /// when the gap between random access points exceeds a single part.
    pub fn with_preroll(mut self, preroll: f64) -> Result<Self> {
        ensure!(
            (-0.4..=15.).contains(&preroll),
            "Video did not seek to the requested position"
        );
        self.length += preroll;
        ensure!(self.length > 0., "Missing video at the requested position");
        self.first_parts = (((preroll + 0.25) / PART).ceil() as usize).clamp(1, self.count());
        Ok(self)
    }

    pub fn playlist(self, mp4: bool, text: bool) -> String {
        let version = if mp4 { 7 } else { 3 };
        let target = PART as usize * self.first_parts;
        let mut out = format!(
            "#EXTM3U\n#EXT-X-VERSION:{version}\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n"
        );
        if mp4 && !text {
            out.push_str("#EXT-X-MAP:URI=\"init.mp4\"\n");
        }
        let ext = if text {
            "vtt"
        } else if mp4 {
            "m4s"
        } else {
            "ts"
        };
        let mut id = 0;
        while id < self.count() {
            let next = if id == 0 { self.first_parts } else { id + 1 };
            let end = if next == self.count() {
                self.length
            } else {
                next as f64 * PART
            };
            let length = end - id as f64 * PART;
            writeln!(out, "#EXTINF:{length:.6},\npart{id:06}.{ext}").unwrap();
            id = next;
        }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }

    pub async fn join_preroll(self, dir: &Path) -> Result<()> {
        if self.first_parts <= 1 {
            return Ok(());
        }
        // Only before LOAD, never modify a fragment visible to a client.
        let mut out = fs::OpenOptions::new()
            .append(true)
            .open(dir.join("part000000.m4s"))
            .await?;
        for id in 1..self.first_parts {
            let mut input = fs::File::open(dir.join(format!("part{id:06}.m4s"))).await?;
            tokio::io::copy(&mut input, &mut out).await?;
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await?;
        Ok(())
    }

    /// Atomically published parts can be requested before they exist.
    /// Wait for both video and its timing entry before serving WebVTT.
    pub async fn available(self, dir: &Path, id: usize, mp4: bool, text: bool) -> bool {
        let name = format!("part{id:06}.{}", if mp4 { "m4s" } else { "ts" });
        let file = dir.join(&name);
        timeout(Duration::from_secs(12), async {
            loop {
                if fs::try_exists(&file).await.unwrap_or(false)
                    && (!text
                        || fs::read_to_string(dir.join(INDEX))
                            .await
                            .is_ok_and(|s| s.contains(&name)))
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(70)).await;
            }
        })
        .await
        .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_fixed_timeline_for_video_and_cues_at_a_late_resume() {
        let movie = Vod::new(Some(3600.), 720.)
            .unwrap()
            .with_preroll(10.333)
            .unwrap();
        let video = movie.playlist(true, false);
        let text = movie.playlist(true, true);
        for list in [&video, &text] {
            assert!(list.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
            assert!(list.contains("#EXT-X-TARGETDURATION:12"));
            assert!(list.contains("#EXTINF:12.000000,\npart000000."));
            assert!(!list.contains("part000005."));
            assert!(list.contains("part000006."));
            assert!(list.ends_with("#EXT-X-ENDLIST\n"));
        }
        assert_eq!(movie.index_at(10.333), Some(0));
        assert_eq!(movie.index_at(12.), Some(6));
        assert!(!movie.contains(5));
        assert!(!movie.contains(movie.count()));
    }

    #[test]
    fn malformed_times_and_a_failed_seek_must_not_publish_a_movie_at_zero() {
        for bad in [
            None,
            Some(f64::INFINITY),
            Some(f64::NAN),
            Some(719.),
            Some(1e12),
        ] {
            assert!(Vod::new(bad, 720.).is_none());
        }
        let movie = Vod::new(Some(3600.), 720.).unwrap();
        for wrong in [720., -30., f64::NAN, f64::INFINITY] {
            assert!(movie.with_preroll(wrong).is_err());
        }
        let end = Vod::new(Some(724.021), 720.).unwrap();
        assert_eq!(end.count(), 2);
        assert!(
            end.playlist(false, false)
                .contains("#EXTINF:2.021000,\npart000001.ts")
        );
    }

    #[test]
    fn remote_seek_requires_matching_video_and_receiver_position() {
        let movie = Vod::new(Some(3600.), 720.).unwrap();
        let seek = |time, part| movie.requested_time(720., 733., time, part);
        assert_eq!(seek(111., 55), Some(831.));
        assert_eq!(seek(0., 0), None);
        assert_eq!(seek(111., usize::MAX), None);
        assert_eq!(seek(111., 7), None);
    }
}
