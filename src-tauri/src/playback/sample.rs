//! Read a small independent sample. No mpv seek, track change or history write.
//! Only the native player can supply a file, URL or FFmpeg stream index.
use super::{Inner, PlaybackService};
use kinora_playback::TrackKind;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore};

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Request {
    Scene { review: u32, seconds: f64 },
    Seek { seconds: f64 },
    Audio { id: i64 },
    Subtitle { id: i64 },
}

#[derive(PartialEq, Clone, Copy)]
enum Sample {
    Scene,
    Audio(u32),
    Subtitle(u32),
}

fn target(inner: &Inner, location: &str, request: Request) -> Option<(String, Sample, f64)> {
    let (key, source) = inner.source.as_ref()?;
    let s = inner.player.as_ref()?.snapshot();
    if key != location
        || s.location.as_deref() != Some(location)
        || s.idle
        || s.checking_resume
        || inner.cast.is_some()
        || inner.transcoded.is_some()
    {
        return None;
    }
    let track = |id, kind| {
        s.tracks
            .iter()
            .find(|t| t.id == id && t.kind == kind && !t.external)?
            .ff_index
    };
    let (sample, at) = match request {
        Request::Seek { seconds }
            if s.has_video
                && s.resume_review.is_none()
                && (0.0..s.duration?).contains(&seconds) =>
        {
            (Sample::Scene, seconds)
        }
        Request::Scene { review, seconds } => {
            let r = s.resume_review?;
            if review != r.id || !(0.0..r.duration).contains(&seconds) {
                return None;
            }
            (Sample::Scene, seconds)
        }
        Request::Audio { id } if s.resume_review.is_none() => {
            (Sample::Audio(track(id, TrackKind::Audio)?), s.position)
        }
        Request::Subtitle { id } if s.resume_review.is_none() => (
            Sample::Subtitle(track(id, TrackKind::Subtitle)?),
            s.position,
        ),
        _ => return None,
    };
    Some((source.url().to_owned(), sample, at))
}

impl PlaybackService {
    pub(crate) async fn sample(&self, location: &str, request: Request) -> Option<Vec<u8>> {
        static DECODER: Semaphore = Semaphore::const_new(1);
        let _permit = DECODER.try_acquire().ok()?;
        let (source, sample, at) = target(&self.lock(), location, request)?;
        let bytes = tokio::time::timeout(Duration::from_secs(8), decode(&source, sample, at))
            .await
            .ok()??;
        let (current, actual, _) = target(&self.lock(), location, request)?;
        (current == source && sample == actual).then_some(bytes)
    }
}

async fn decode(source: &str, sample: Sample, at: f64) -> Option<Vec<u8>> {
    let bridge = kinora_cast::LocalInput::bridge(source).await.ok()?;
    let input = bridge.as_ref().map_or(source, |b| b.url());
    let protocols = if input.starts_with("http://127.0.0.1:") {
        "http,tcp"
    } else if Path::new(input).is_absolute() && tokio::fs::metadata(input).await.ok()?.is_file() {
        "file"
    } else {
        return None;
    };
    let mut cmd = Command::new(kinora_media::tool_path("ffmpeg"));
    cmd.args([
        "-nostdin",
        "-v",
        "quiet",
        "-threads",
        "2",
        "-protocol_whitelist",
        protocols,
        "-format_whitelist",
        "matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,avi,mpegts,mpeg,ogg",
        "-ss",
        &format!("{:.3}", at.max(0.)),
        "-i",
        input,
    ]);
    let limit = match sample {
        Sample::Scene => {
            cmd.args([
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
                "-vf",
                "scale=320:-2",
                "-threads",
                "1",
                "-c:v",
                "mjpeg",
                "-f",
                "mjpeg",
            ]);
            256_000
        }
        Sample::Audio(index) => {
            cmd.args([
                "-map",
                &format!("0:{index}"),
                "-t",
                "6",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-c:a",
                "pcm_s16le",
                "-f",
                "s16le",
            ]);
            192_000
        }
        Sample::Subtitle(index) => {
            cmd.args([
                "-map",
                &format!("0:{index}"),
                "-t",
                "45",
                "-frames:s",
                "4",
                "-c:s",
                "webvtt",
                "-f",
                "webvtt",
            ]);
            16_384
        }
    };
    let mut child = cmd
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > limit || !child.wait().await.ok()?.success() {
        return None;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn independent_samples_from_real_tracks_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let subs = dir.path().join("text.srt");
        std::fs::write(&subs, "1\n00:00:01,100 --> 00:00:02,800\nTest subtitle\n").unwrap();
        let clip = dir.path().join("preview.mkv");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=s=160x90:d=8",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=d=8",
                    "-i"
                ])
                .arg(subs)
                .args(["-c:v", "mpeg4", "-c:a", "aac", "-c:s", "srt"])
                .arg(&clip)
                .status()
                .await
                .unwrap()
                .success()
        );
        let file = clip.to_str().unwrap();
        assert!(
            decode(file, Sample::Scene, 2.)
                .await
                .unwrap()
                .starts_with(&[0xff, 0xd8])
        );
        let pcm = decode(file, Sample::Audio(1), 0.5).await.unwrap();
        assert!((180_000..=192_000).contains(&pcm.len()));
        let vtt = decode(file, Sample::Subtitle(2), 0.5).await.unwrap();
        assert!(String::from_utf8(vtt).unwrap().contains("Test subtitle"));
        assert!(decode(file, Sample::Audio(42), 0.).await.is_none());
        assert!(decode("relative.mkv", Sample::Scene, 0.).await.is_none());

        // Simulate the seekable loopback URL of the torrent/RD player.
        use tokio::io::AsyncWriteExt;
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/stream", server.local_addr().unwrap());
        let data = std::fs::read(&clip).unwrap();
        let serve = tokio::spawn(async move {
            while let Ok((mut peer, _)) = server.accept().await {
                let mut request = [0; 4096];
                let Ok(size) = peer.read(&mut request).await else {
                    continue;
                };
                let start = String::from_utf8_lossy(&request[..size])
                    .lines()
                    .find_map(|line| {
                        line.strip_prefix("Range: bytes=")?
                            .split('-')
                            .next()?
                            .parse::<usize>()
                            .ok()
                    })
                    .unwrap_or(0);
                if start >= data.len() {
                    continue;
                }
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    data.len() - 1,
                    data.len(),
                    data.len() - start
                );
                let _ = peer.write_all(head.as_bytes()).await;
                let _ = peer.write_all(&data[start..]).await;
            }
        });
        let result =
            tokio::time::timeout(Duration::from_secs(8), decode(&url, Sample::Scene, 5.)).await;
        serve.abort();
        assert!(result.unwrap().unwrap().starts_with(&[0xff, 0xd8]));
    }
}
