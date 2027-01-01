//! One Google Cast V2 sender per movie. The Default Media Receiver pulls
//! bytes over LAN while Kinora continues to handle torrent pieces locally.

pub mod phone;
mod protocol;
mod receiver;
pub use receiver::{Jump, Receiver, TrackChoice};
mod relay;
mod transcode;
mod vod;
use relay::Relay;
pub use transcode::{Media, Quality};

use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

pub use protocol::{Command as Control, LoadRejected, Session, SessionEnd, Status};

/// Keep remote addresses out of FFmpeg arguments. The Android binary only
/// understands HTTP. This short-lived loopback relay also handles HTTPS for
/// local subtitle tools without disclosing the upstream URL to the WebView.
pub struct LocalInput(Relay);

impl LocalInput {
    pub async fn bridge(source: &str) -> Result<Option<Self>> {
        if !(source.starts_with("https://")
            || (source.starts_with("http://") && !source.starts_with("http://127.0.0.1:")))
        {
            return Ok(None);
        }
        let ip = Ipv4Addr::LOCALHOST.into();
        Ok(Some(Self(
            Relay::start(ip, ip, source.to_string(), "application/octet-stream", None).await?,
        )))
    }

    pub fn url(&self) -> &str {
        &self.0.movie
    }
}

/// libmpv, FFmpeg and Matroska may report different names for the same
/// picture stream. These cannot be converted to WebVTT without OCR.
pub fn bitmap_subtitle(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "hdmv_pgs_subtitle"
            | "pgssub"
            | "pgs"
            | "s_hdmv/pgs"
            | "dvd_subtitle"
            | "dvdsub"
            | "vobsub"
            | "s_vobsub"
            | "dvb_subtitle"
            | "dvbsub"
            | "s_dvbsub"
            | "xsub"
    )
}

#[derive(serde::Serialize)]
pub struct Device {
    /// An untrusted mDNS hint for quality preferences only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub address: Ipv4Addr,
}

fn receiver_id(raw: &str) -> Option<String> {
    let id = raw.replace('-', "");
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_ascii_lowercase())
}

pub fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// Blocking mDNS browse. Run off the UI and async runtime threads.
pub fn discover() -> Result<Vec<Device>> {
    let daemon = ServiceDaemon::new()?;
    let events = daemon.browse("_googlecast._tcp.local.")?;
    let until = Instant::now() + Duration::from_secs(3);
    let mut found = BTreeMap::new();
    while let Ok(event) = events.recv_timeout(until.saturating_duration_since(Instant::now())) {
        if let ServiceEvent::ServiceResolved(info) = event
            && info.get_port() == 8009
            // Cast capability bit 0 is VIDEO_OUT. Older receivers may
            // omit the field. Keep those, but skip audio-only speakers.
            && info.get_property_val_str("ca").and_then(|v| v.parse::<u32>().ok())
                .is_none_or(|caps| caps & 1 != 0)
        {
            for address in info.get_addresses_v4().into_iter().filter(|ip| local(*ip)) {
                let name = info
                    .get_property_val_str("fn")
                    .unwrap_or(info.get_hostname());
                found.insert(
                    address,
                    Device {
                        id: info.get_property_val_str("id").and_then(receiver_id),
                        name: name.to_string(),
                        address,
                    },
                );
            }
        }
        if Instant::now() >= until {
            break;
        }
    }
    let _ = daemon.shutdown();
    Ok(found.into_values().collect())
}

#[derive(Clone)]
pub struct Movie {
    pub receiver: Receiver,
    pub source: String,
    pub title: String,
    pub position: f64,
    pub paused: bool,
    pub subtitles: Option<Subtitles>,
}

#[derive(Clone)]
pub struct Subtitles {
    /// mpv's external-filename, or the movie itself for embedded text.
    pub source: String,
    /// FFmpeg stream index in the input, if known.
    pub index: Option<u32>,
    pub language: String,
    pub delay: f64,
}

// The Android spawn watchdog can block for several attempts. Keep
// cancellation, timeouts and the HTTP relay responsive while it runs.
async fn spawn_ffmpeg(mut cmd: Command) -> Result<tokio::process::Child> {
    Ok(tokio::task::spawn_blocking(move || kinora_media::spawn(&mut cmd)).await??)
}

impl Subtitles {
    pub async fn webvtt(&self) -> Result<Vec<u8>> {
        // Stream only the selected text track into memory. In particular,
        // never read the torrent to extract a sidecar from Open Streams.
        const LIMIT: u64 = 8 * 1024 * 1024;
        let mut cmd = Command::new(kinora_media::tool_path("ffmpeg"));
        cmd.args(["-nostdin", "-v", "error", "-copyts", "-itsoffset"])
            .arg(self.delay.to_string())
            .args(["-protocol_whitelist", "file,http,https,tcp,tls", "-i"])
            .arg(&self.source)
            // Drop cues shifted before zero so FFmpeg will not move all
            // subsequent lines forward to compensate for a negative start.
            .args(["-ss", "0", "-map"])
            .arg(
                self.index
                    .map_or_else(|| "0:s:0".into(), |i| format!("0:{i}")),
            )
            .args(["-c:s", "webvtt", "-f", "webvtt", "pipe:1"])
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = spawn_ffmpeg(cmd).await?;
        let mut bytes = vec![];
        child
            .stdout
            .take()
            .unwrap()
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .await?;
        ensure!(bytes.len() as u64 <= LIMIT, "Subtitle track is too large");
        ensure!(
            child.wait().await?.success()
                && bytes.starts_with(b"WEBVTT")
                && bytes.windows(3).any(|w| w == b"-->"),
            "Cannot convert the selected subtitles. Choose an SRT or WebVTT file."
        );
        Ok(bytes)
    }
}

impl Movie {
    fn embedded(&self) -> Option<&Subtitles> {
        self.subtitles
            .as_ref()
            .filter(|s| s.index.is_some() && s.source == self.source)
    }

    fn mime(&self) -> Option<&'static str> {
        let path = self.source.split(['?', '#']).next().unwrap_or_default();
        match path.rsplit('.').next()?.to_ascii_lowercase().as_str() {
            "webm" => Some("video/webm"),
            "mp4" | "m4v" | "mov" => Some("video/mp4"),
            "mkv" => Some("video/x-matroska"),
            "avi" => Some("video/x-msvideo"),
            "ts" => Some("video/mp2t"),
            "mpg" | "mpeg" => Some("video/mpeg"),
            _ => None,
        }
    }

    fn plan(&self, media: &Media) -> Option<transcode::Plan> {
        let mime = self.mime();
        let remote = self.source.starts_with("https://") || self.source.starts_with("http://");
        // Scanning all subtitles before LOAD could fetch every torrent piece.
        let alongside = self.embedded().is_some() && remote;
        // A direct MP4 LOAD can show a frame from zero before seeking.
        let resume = media.quality == Quality::Auto
            && mime == Some("video/mp4")
            && media.video == "h264"
            && self.position >= 1.
            && vod::Vod::new(media.duration, self.position).is_some();
        let adaptive =
            self.receiver.enabled() && media.quality == Quality::Auto && media.height > 720;
        media.plan(if alongside || resume || adaptive {
            None
        } else {
            mime
        })
    }

    /// Plan using the same container, selected streams and resume rules
    /// as LOAD. This never opens the file or reads torrent pieces.
    pub async fn preview(&self, media: &Media) -> Result<&'static str> {
        match self.plan(media) {
            None => Ok("direct"),
            Some(p) if p.height.is_none() => Ok("remux"),
            Some(_) => {
                let available = timeout(Duration::from_secs(2), transcode::encoder_available())
                    .await
                    .context("Timed out checking the video encoder")?;
                ensure!(
                    available,
                    "H.264 encoding unavailable. Choose a compatible source or use Kinora Server."
                );
                Ok("encode")
            }
        }
    }

    pub async fn cast(&self, address: Ipv4Addr) -> Result<Session> {
        self.cast_with(
            address,
            Media {
                quality: Quality::Original,
                ..Default::default()
            },
        )
        .await
    }

    /// Only call with a per-receiver grant returned by the paired server.
    pub async fn cast_from_server(
        &self,
        address: Ipv4Addr,
        base: &str,
        duration: Option<f64>,
        manifest_text: bool,
        progress: impl Fn(&'static str),
    ) -> Result<Session> {
        ensure!(local(address), "Enter the Chromecast's local IPv4 address");
        let mut movie = self.clone();
        movie.source = format!("{base}/master.m3u8");
        // Stream grants deliver text through the HLS manifest. A separate
        // full-length WebVTT request would read the entire torrent.
        if manifest_text {
            movie.subtitles = None;
        }
        timeout(
            Duration::from_secs(if self.receiver.enabled() { 68 } else { 32 }),
            Session::start(
                std::net::SocketAddrV4::new(address, 8009),
                &movie,
                transcode::HLS,
                None,
                None,
                duration,
                progress,
            ),
        )
        .await?
    }

    /// Send compatible H.264 or HEVC without encoding it, from the machine that has
    /// the file. Fails early when the video would have to be encoded, so a
    /// small server can choose its own rendition instead.
    pub async fn cast_copied(
        &self,
        address: Ipv4Addr,
        mut media: Media,
        progress: impl Fn(&'static str),
    ) -> Result<Session> {
        media.quality = Quality::Auto;
        media.copy_only = true;
        // Always segment, also for MP4: the receiver then gets the text
        // track and the resume position the same way for every container.
        let plan = media
            .plan(None)
            .filter(|p| p.height.is_none())
            .context("This video needs encoding")?;
        self.load_once(address, media, Some(plan), &progress).await
    }

    pub async fn cast_with(&self, address: Ipv4Addr, media: Media) -> Result<Session> {
        self.cast_with_progress(address, media, |_| {}).await
    }

    pub async fn cast_with_progress(
        &self,
        address: Ipv4Addr,
        media: Media,
        progress: impl Fn(&'static str),
    ) -> Result<Session> {
        let plan = self.plan(&media);
        let first = self
            .load_once(address, media.clone(), plan, &progress)
            .await;
        if media.quality != Quality::Auto
            || !first
                .as_ref()
                .is_err_and(|e| e.is::<protocol::LoadRejected>())
        {
            return first;
        }
        let mut fallback = media;
        fallback.quality = Quality::Mobile;
        let mut retry = self.plan(&fallback);
        // A receiver that rejected the copied fMP4 should get a
        // different container as well as a more conservative encoding.
        if plan.is_some_and(|p| p.height.is_none())
            && vod::Vod::new(fallback.duration, self.position).is_some()
            && let Some(p) = retry.as_mut()
        {
            p.fmp4 = false;
        }
        self.load_once(address, fallback, retry, &|phase| {
            progress(if matches!(phase, "connect" | "video") {
                "fallback"
            } else {
                phase
            });
        })
        .await
    }

    async fn load_once(
        &self,
        address: Ipv4Addr,
        media: Media,
        plan: Option<transcode::Plan>,
        progress: &impl Fn(&'static str),
    ) -> Result<Session> {
        ensure!(local(address), "Enter the Chromecast's local IPv4 address");
        let mime = self.mime();
        let embedded = self.embedded().is_some();
        let mime = if plan.is_some() {
            transcode::HLS
        } else {
            mime.unwrap_or("video/mp4")
        };
        let mut movie = self.clone();
        let mut bridge = None;
        // Android FFmpeg has HTTP only. Keep HTTPS and any signed query
        // inside reqwest, even when extracting an embedded subtitle.
        if (plan.is_some()
            || self
                .subtitles
                .as_ref()
                .is_some_and(|s| s.source == self.source))
            && let Some(LocalInput(input)) = LocalInput::bridge(&self.source).await?
        {
            if let Some(sub) = movie.subtitles.as_mut().filter(|s| s.source == self.source) {
                sub.source = input.movie.clone();
            }
            if plan.is_some() {
                movie.source = input.movie.clone();
            }
            bridge = Some(input);
        }
        let segmented = plan.is_some() && embedded;
        if movie.subtitles.is_some() && !segmented {
            progress("subtitles");
        }
        let vtt = match &movie.subtitles {
            Some(_) if segmented => None,
            Some(s) => Some(
                timeout(Duration::from_secs(12), s.webvtt())
                    .await
                    .context("Subtitle conversion timed out. Try Automatic quality or an external SRT file.")??,
            ),
            None => None,
        };
        let duration = media.duration;
        let conversion = plan.map(|plan| protocol::Conversion {
            media,
            plan,
            movie: movie.clone(),
            vtt: vtt.clone(),
            _bridge: bridge,
        });
        timeout(
            Duration::from_secs(if self.receiver.enabled() { 106 } else { 72 }),
            Session::start(
                std::net::SocketAddrV4::new(address, 8009),
                &movie,
                mime,
                vtt,
                conversion,
                duration,
                progress,
            ),
        )
        .await
        .context("Chromecast did not load the movie. Check the network and video format.")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_preference_id_accepts_only_uuid_values() {
        assert_eq!(
            receiver_id("ABCDEF12-3456-7890-1234-ABCDEF123456").as_deref(),
            Some("abcdef12345678901234abcdef123456")
        );
        assert!(receiver_id("a TV name").is_none());
        assert!(receiver_id("https://example.test/secret/token").is_none());
    }

    #[test]
    fn only_a_local_receiver_can_be_selected() {
        assert!(local(Ipv4Addr::new(192, 168, 0, 100)));
        assert!(!local(Ipv4Addr::LOCALHOST));
        assert!(!local(Ipv4Addr::new(8, 8, 8, 8)));
    }

    #[tokio::test]
    async fn preview_uses_the_resume_and_selected_track_rules_without_fetching_media() {
        let mut movie = Movie {
            receiver: Default::default(),
            source: "https://example.invalid/test.mp4".into(),
            title: "Test".into(),
            position: 0.,
            paused: true,
            subtitles: None,
        };
        let mut media = Media {
            video: "h264".into(),
            width: 1280,
            height: 720,
            audio: Some("aac".into()),
            duration: Some(3600.),
            ..Default::default()
        };
        assert_eq!(movie.preview(&media).await.unwrap(), "direct");
        movie.position = 720.;
        assert_eq!(movie.preview(&media).await.unwrap(), "remux");
        movie.position = 0.;
        media.alternate_audio = true;
        assert_eq!(movie.preview(&media).await.unwrap(), "remux");
        media.alternate_audio = false;
        movie.subtitles = Some(Subtitles {
            source: movie.source.clone(),
            index: Some(3),
            language: "sv".into(),
            delay: 0.,
        });
        assert_eq!(movie.preview(&media).await.unwrap(), "remux");
        media.quality = Quality::Mobile;
        assert_eq!(movie.preview(&media).await.unwrap(), "encode");
    }

    #[tokio::test]
    async fn extracts_only_the_selected_embedded_track() {
        let dir = tempfile::tempdir().unwrap();
        let mp4 = dir.path().join("two.mp4");
        for (file, text) in [("en.srt", "Hello"), ("sv.srt", "Hej")] {
            std::fs::write(
                dir.path().join(file),
                format!("1\n00:00:02,100 --> 00:00:04,300\n{text}\n"),
            )
            .unwrap();
        }
        let status = Command::new(kinora_media::tool_path("ffmpeg"))
            .current_dir(dir.path())
            .args([
                "-v", "error", "-i", "en.srt", "-i", "sv.srt", "-map", "0:s", "-map", "1:s",
                "-c:s", "mov_text",
            ])
            .arg(&mp4)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let track = Subtitles {
            source: mp4.display().to_string(),
            index: Some(1),
            language: "sv".into(),
            delay: 0.,
        };
        let vtt = String::from_utf8(track.webvtt().await.unwrap()).unwrap();
        assert!(vtt.contains("Hej"));
        assert!(!vtt.contains("Hello"));
    }

    #[tokio::test]
    async fn external_srt_keeps_timing_delay_and_swedish_text() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Film.sv.srt");
        std::fs::write(
            &file,
            "1\r\n00:00:02,100 --> 00:00:04,300\r\nHallå världen!\r\n",
        )
        .unwrap();
        let track = Subtitles {
            source: file.display().to_string(),
            index: None,
            language: "sv".into(),
            delay: 0.4,
        };
        let vtt = String::from_utf8(track.webvtt().await.unwrap()).unwrap();
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("00:02.500 --> 00:04.700"));
        assert!(vtt.contains("Hallå världen!"));
        std::fs::write(
            &file,
            "1\n00:00:00,000 --> 00:00:01,000\nFirst\n\n2\n00:00:04,000 --> 00:00:05,000\nSecond\n",
        )
        .unwrap();
        let track = Subtitles {
            delay: -2.,
            ..track
        };
        let vtt = String::from_utf8(track.webvtt().await.unwrap()).unwrap();
        assert!(vtt.contains("00:02.000 --> 00:03.000"));
        std::fs::write(file, b"invalid subtitles").unwrap();
        assert!(track.webvtt().await.is_err());
    }
}
