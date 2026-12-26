use std::{net::Ipv4Addr, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use prost::Message;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::mpsc,
    time::{Instant, interval, timeout},
};
use tokio_native_tls::{TlsConnector, TlsStream, native_tls};

use crate::{
    Media, Movie,
    relay::Relay,
    transcode::{self, HLS, Job, Plan},
};

/// Only an explicit media rejection warrants retrying the load in another
/// format. Retrying authentication, cancellation or LAN errors wastes time.
#[derive(Debug)]
pub(crate) struct LoadRejected;

impl std::fmt::Display for LoadRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chromecast could not load this format")
    }
}

impl std::error::Error for LoadRejected {}

const RECEIVER: &str = "receiver-0";
const APP: &str = "CC1AD845"; // Google Default Media Receiver
const CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const CONTROL: &str = "urn:x-cast:com.google.cast.receiver";
const MEDIA: &str = "urn:x-cast:com.google.cast.media";

/// cast_channel.proto CastMessage. We use only the UTF-8 payload.
#[derive(Message)]
struct Frame {
    #[prost(int32, required, tag = "1")]
    version: i32,
    #[prost(string, required, tag = "2")]
    source: String,
    #[prost(string, required, tag = "3")]
    destination: String,
    #[prost(string, required, tag = "4")]
    namespace: String,
    #[prost(int32, required, tag = "5")]
    kind: i32,
    #[prost(string, optional, tag = "6")]
    payload: Option<String>,
}

struct Channel {
    socket: TlsStream<TcpStream>,
    buffer: Vec<u8>,
    request: u64,
}

impl Channel {
    async fn send(&mut self, to: &str, namespace: &str, mut data: Value) -> Result<()> {
        if matches!(namespace, CONTROL | MEDIA) {
            self.request += 1;
            data["requestId"] = json!(self.request);
        }
        let frame = Frame {
            source: "sender-0".into(),
            destination: to.into(),
            namespace: namespace.into(),
            payload: Some(data.to_string()),
            ..Default::default()
        }
        .encode_to_vec();
        timeout(Duration::from_secs(5), async {
            self.socket.write_u32(frame.len() as u32).await?;
            self.socket.write_all(&frame).await?;
            self.socket.flush().await
        })
        .await??;
        Ok(())
    }

    // Only read_buf can be cancelled when a command arrives mid-frame.
    async fn read(&mut self) -> Result<Frame> {
        loop {
            if self.buffer.len() >= 4 {
                let n = u32::from_be_bytes(self.buffer[..4].try_into().unwrap()) as usize;
                ensure!(
                    (1..=1024 * 1024).contains(&n),
                    "Invalid Cast message length"
                );
                if self.buffer.len() >= n + 4 {
                    let frame = Frame::decode(&self.buffer[4..n + 4])?;
                    self.buffer.drain(..n + 4);
                    return Ok(frame);
                }
            }
            ensure!(
                self.socket.read_buf(&mut self.buffer).await? > 0,
                "Chromecast disconnected"
            );
        }
    }

    async fn receive(&mut self, frame: Frame) -> Result<Value> {
        if frame.kind != 0 {
            return Ok(Value::Null);
        }
        let data: Value = serde_json::from_str(frame.payload.as_deref().unwrap_or("null"))?;
        match data["type"].as_str().unwrap_or_default() {
            "PING" => {
                self.send(&frame.source, HEARTBEAT, json!({"type":"PONG"}))
                    .await?
            }
            "CLOSE" => bail!("Chromecast closed the connection"),
            "LOAD_FAILED" => return Err(LoadRejected.into()),
            "LAUNCH_ERROR"
            | "LOAD_CANCELLED"
            | "INVALID_REQUEST"
            | "INVALID_PLAYER_STATE"
            | "ERROR" => {
                bail!("Chromecast rejected the request ({})", data["type"]);
            }
            _ => {}
        }
        Ok(data)
    }

    async fn launch(&mut self) -> Result<String> {
        self.send(RECEIVER, CONNECTION, json!({"type":"CONNECT"}))
            .await?;
        self.send(RECEIVER, CONTROL, json!({"type":"GET_STATUS"}))
            .await?;
        let mut launched = false;
        loop {
            let frame = self.read().await?;
            let data = self.receive(frame).await?;
            if data["type"] != "RECEIVER_STATUS" {
                continue;
            }
            if let Some(id) = data["status"]["applications"]
                .as_array()
                .and_then(|apps| apps.iter().find(|app| app["appId"] == APP))
                .and_then(|app| app["transportId"].as_str())
            {
                self.send(id, CONNECTION, json!({"type":"CONNECT"})).await?;
                return Ok(id.to_string());
            }
            if !launched {
                self.send(RECEIVER, CONTROL, json!({"type":"LAUNCH","appId":APP}))
                    .await?;
                launched = true;
            }
        }
    }
}

fn load(movie: &Movie, relay: &Relay, mime: &str) -> Value {
    let mut request = json!({
        "type":"LOAD", "autoplay": !movie.paused, "currentTime":movie.position,
        "media": {
            "contentId":relay.movie, "contentType":mime, "streamType":"BUFFERED",
            "metadata":{"metadataType":1,"title":movie.title}
        }
    });
    if mime == HLS {
        request["currentTime"] = json!(0);
        request["media"]["hlsSegmentFormat"] = json!("TS");
        request["media"]["hlsVideoSegmentFormat"] = json!("MPEG2_TS");
    }
    if let (Some(url), Some(sub)) = (&relay.captions, &movie.subtitles) {
        request["media"]["tracks"] = json!([{
            "trackId":1, "type":"TEXT", "subtype":"SUBTITLES", "trackContentId":url,
            "trackContentType":"text/vtt", "language":sub.language, "name":sub.language
        }]);
        request["activeTrackIds"] = json!([1]);
    }
    request
}

#[derive(Debug)]
pub enum Command {
    Pause(bool),
    Seek(f64),
    Volume(f64),
    Mute(bool),
    Subtitle(Option<i64>),
    Stop,
}

#[derive(Debug, PartialEq)]
pub enum SessionEnd {
    Stopped,
    Finished,
    Subtitle(Option<i64>),
}

fn idle_end(state: &Value) -> Result<SessionEnd> {
    match state["idleReason"].as_str() {
        Some("ERROR") => bail!("Chromecast could not play this movie"),
        Some("FINISHED") => Ok(SessionEnd::Finished),
        _ => Ok(SessionEnd::Stopped),
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Status {
    pub position: f64,
    pub paused: bool,
    pub buffering: bool,
    pub volume: f64,
    pub muted: bool,
}

pub(crate) struct Conversion {
    pub movie: Movie,
    pub media: Media,
    pub plan: Plan,
    pub vtt: Option<Vec<u8>>,
    pub _bridge: Option<Relay>,
}

impl Conversion {
    async fn prepare(&self, offset: f64) -> Result<Job> {
        timeout(Duration::from_secs(24), async {
            let mut plan = self.plan;
            let mut planar = false;
            loop {
                let mut job = Job::start(&self.movie, &self.media, plan, offset, planar).await?;
                match job.ready().await {
                    Ok(()) => return Ok(job),
                    // If stream copy fails before the first segment, retry
                    // with a full encode and the same playback position.
                    Err(_) if plan.height.is_none() => {
                        plan = Plan {
                            height: Some(if self.media.height <= 720 { 720 } else { 1080 }),
                            encode_audio: true,
                        };
                    }
                    // MediaCodec encoders differ in accepted YUV layouts.
                    Err(_) if cfg!(target_os = "android") && !planar => planar = true,
                    Err(error) => return Err(error),
                }
                job.stop().await;
            }
        })
        .await
        .context("Timed out converting the video for Chromecast")?
    }

    async fn relay(
        &self,
        local: std::net::IpAddr,
        peer: std::net::IpAddr,
        job: Job,
        offset: f64,
    ) -> Result<Relay> {
        let vtt = self
            .vtt
            .as_deref()
            .map(|bytes| transcode::captions(bytes, offset));
        Relay::hls(local, peer, job, vtt).await
    }
}

pub struct Session {
    conversion: Option<Conversion>,
    offset: f64,
    channel: Channel,
    transport: String,
    relay: Relay,
    id: u64,
    text_track: Option<u64>,
    pub status: Status,
}

impl Session {
    pub(crate) async fn start(
        address: Ipv4Addr,
        movie: &Movie,
        mime: &'static str,
        vtt: Option<Vec<u8>>,
        conversion: Option<Conversion>,
        progress: impl Fn(&'static str),
    ) -> Result<Self> {
        let offset = if conversion.is_some() {
            movie.position.max(0.)
        } else {
            0.
        };
        progress("connect");
        // Test the LAN connection while the first segments are produced.
        let prepare = async {
            match &conversion {
                Some(c) => {
                    progress("video");
                    c.prepare(offset).await.map(Some)
                }
                None => Ok(None),
            }
        };
        let connect = async {
            timeout(Duration::from_secs(6), TcpStream::connect((address, 8009)))
                .await
                .context("Chromecast connection timed out. Check Wi-Fi and VPN settings.")?
                .context("Cannot connect to Chromecast. Check Wi-Fi and VPN settings.")
        };
        let (socket, job) = tokio::try_join!(connect, prepare)?;
        progress("receiver");
        let local = socket.local_addr()?.ip();
        // Receivers use self-signed certificates. Keep this connector private
        // to the chosen LAN device, never use it for the HTTP media source.
        let tls = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()?;
        let socket = timeout(
            Duration::from_secs(5),
            TlsConnector::from(tls).connect(&address.to_string(), socket),
        )
        .await
        .context("Chromecast handshake timed out")??;
        let mut channel = Channel {
            socket,
            buffer: vec![],
            request: 0,
        };
        let relay = if let (Some(c), Some(job)) = (&conversion, job) {
            c.relay(local, address.into(), job, offset).await?
        } else {
            Relay::start(local, address.into(), movie.source.clone(), mime, vtt).await?
        };
        let transport = timeout(Duration::from_secs(10), channel.launch())
            .await
            .context("Chromecast did not open the media receiver")??;
        progress("load");
        channel
            .send(&transport, MEDIA, load(movie, &relay, mime))
            .await?;
        let mut session = Self {
            offset,
            conversion,
            channel,
            transport,
            relay,
            id: 0,
            text_track: None,
            status: Status {
                position: movie.position,
                paused: movie.paused,
                volume: 100.,
                ..Default::default()
            },
        };
        timeout(Duration::from_secs(18), session.wait_for_load()).await
            .context("Chromecast could not load the video. Allow local network traffic and check VPN settings.")??;
        Ok(session)
    }

    async fn wait_for_load(&mut self) -> Result<()> {
        let mut ping = interval(Duration::from_secs(5));
        loop {
            let frame = tokio::select! {
                frame = self.channel.read() => frame?,
                _ = ping.tick() => {
                    self.channel.send(RECEIVER,HEARTBEAT,json!({"type":"PING"})).await?;
                    continue;
                }
            };
            let data = self.channel.receive(frame).await?;
            if data["type"] != "MEDIA_STATUS" {
                continue;
            }
            let state = &data["status"][0];
            if state["media"]["contentId"] != self.relay.movie
                && data["requestId"] != self.channel.request
            {
                continue;
            }
            if state["playerState"] == "IDLE" {
                if state["idleReason"] == "ERROR" {
                    return Err(LoadRejected.into());
                }
                bail!("Chromecast stopped loading the video");
            }
            self.id = state["mediaSessionId"]
                .as_u64()
                .context("Missing Cast session")?;
            self.text_track = self.relay.captions.as_ref().map(|_| 1);
            self.update(state);
            if let Some(id) = self.text_track
                && !self.status.buffering
                && !state["activeTrackIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|t| t == id))
            {
                // Some firmware ignores the default on initial LOAD.
                self.media(json!({"type":"EDIT_TRACKS_INFO","activeTrackIds":[id]}))
                    .await?;
            }
            return Ok(());
        }
    }

    // HLS is generated progressively. Reopen at the requested time even
    // when the receiver has not seen that part of the movie yet.
    async fn seek_hls(&mut self, target: f64) -> Result<()> {
        let c = self.conversion.as_ref().unwrap();
        let offset = target
            .max(0.)
            .min(c.media.duration.map_or(f64::MAX, |d| (d - 0.1).max(0.)));
        let socket = self.channel.socket.get_ref().get_ref().get_ref();
        let local = socket.local_addr()?.ip();
        let peer = socket.peer_addr()?.ip();
        // Release the phone's hardware encoder before acquiring it again.
        if let Some(mut job) = self.relay.job.take() {
            job.stop().await;
        }
        let job = {
            let ready = c.prepare(offset);
            tokio::pin!(ready);
            let mut ping = interval(Duration::from_secs(4));
            loop {
                tokio::select! {
                    result=&mut ready=>break result?,
                    _=ping.tick()=>self.channel.send(RECEIVER,HEARTBEAT,json!({"type":"PING"})).await?,
                    frame=self.channel.read()=>{self.channel.receive(frame?).await?;}
                }
            }
        };
        self.relay = c.relay(local, peer, job, offset).await?;
        self.offset = offset;
        self.status.position = offset;
        let mut msg = load(&c.movie, &self.relay, HLS);
        msg["autoplay"] = json!(!self.status.paused);
        self.channel.send(&self.transport, MEDIA, msg).await?;
        self.wait_for_load().await
    }

    fn update(&mut self, state: &Value) {
        // The receiver assigns IDs for in-manifest HLS tracks. Never
        // assume track 1 is text (it may be the audio rendition).
        if self
            .relay
            .job
            .as_ref()
            .is_some_and(|j| j.embedded.is_some())
            && let Some(id) = state["media"]["tracks"]
                .as_array()
                .and_then(|tracks| tracks.iter().find(|t| t["type"] == "TEXT"))
                .and_then(|t| t["trackId"].as_u64())
        {
            self.text_track = Some(id);
        }
        let s = &mut self.status;
        s.position = state["currentTime"]
            .as_f64()
            .map_or(s.position, |t| self.offset + t);
        s.buffering = matches!(state["playerState"].as_str(), Some("BUFFERING" | "LOADING"));
        if !s.buffering {
            s.paused = state["playerState"] == "PAUSED";
        }
        if let Some(v) = state["volume"]["level"].as_f64() {
            s.volume = v * 100.;
        }
        s.muted = state["volume"]["muted"].as_bool().unwrap_or(s.muted);
    }

    async fn media(&mut self, mut data: Value) -> Result<()> {
        data["mediaSessionId"] = json!(self.id);
        self.channel.send(&self.transport, MEDIA, data).await
    }

    /// Keep a single owner of the socket. When the player replaces the
    /// movie, dropping its command sender stops only this mediaSessionId.
    pub async fn run(
        mut self,
        commands: &mut mpsc::Receiver<Command>,
        mut report: impl FnMut(Status),
    ) -> Result<SessionEnd> {
        let mut tick = interval(Duration::from_secs(1));
        let mut last_status = Instant::now();
        let mut buffering_since = None;
        let mut count = 0u32;
        // A successful LOAD alone does not mean the TV requested the VTT.
        // Give older firmware one retry after playback actually starts.
        let mut waiting = 0;
        loop {
            tokio::select! {
                command = commands.recv() => {
                    let data = match command {
                        Some(Command::Pause(true)) => json!({"type":"PAUSE"}),
                        Some(Command::Pause(false)) => json!({"type":"PLAY"}),
                        Some(Command::Seek(t)) if self.conversion.is_some() => {
                            self.status.buffering=true;
                            report(self.status);
                            timeout(Duration::from_secs(48),self.seek_hls(t)).await.context("Chromecast seek timed out")??;
                            last_status=Instant::now();
                            waiting=0;
                            buffering_since=None;
                            report(self.status);
                            continue;
                        }
                        Some(Command::Seek(t)) => json!({"type":"SEEK","currentTime":t.max(0.)}),
                        Some(Command::Volume(v)) => json!({"type":"SET_VOLUME","volume":{"level":(v/100.).clamp(0.,1.)}}),
                        Some(Command::Mute(v)) => json!({"type":"SET_VOLUME","volume":{"muted":v}}),
                        Some(Command::Subtitle(track)) => {
                            // Release the relay and any hardware encoder before replacing the TV load.
                            self.media(json!({"type":"STOP"})).await?;
                            return Ok(SessionEnd::Subtitle(track));
                        }
                        Some(Command::Stop) | None => {
                            self.media(json!({"type":"STOP"})).await?;
                            return Ok(SessionEnd::Stopped);
                        }
                    };
                    self.media(data).await?;
                }
                _ = tick.tick() => {
                    if let Some(job) = self.relay.job.as_mut() {
                        job.check()?;
                        if count.is_multiple_of(4) {
                            job.maintain(self.status.position - self.offset).await?;
                        }
                    }
                    ensure!(last_status.elapsed() < Duration::from_secs(20), "Chromecast stopped responding");
                    if self.status.buffering {
                        if buffering_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(35) {
                            let _ = self.media(json!({"type":"STOP"})).await;
                            bail!("Chromecast is stuck buffering. Try 720p or another source.");
                        }
                    } else { buffering_since = None; }
                    if let Some(id) = self.text_track && !self.relay.captions_requested()
                        && !self.status.paused && !self.status.buffering {
                        waiting += 1;
                        if waiting == 4 {
                            self.media(json!({"type":"EDIT_TRACKS_INFO","activeTrackIds":[id]})).await?;
                        }
                        if waiting >= 15 {
                            let _ = self.media(json!({"type":"STOP"})).await;
                            bail!("Chromecast did not request the selected subtitles. Try another subtitle file.");
                        }
                    }
                    if count.is_multiple_of(5) {
                        self.channel.send(RECEIVER,HEARTBEAT,json!({"type":"PING"})).await?;
                    }
                    count += 1;
                    self.media(json!({"type":"GET_STATUS"})).await?;
                }
                frame = self.channel.read() => {
                    let data = self.channel.receive(frame?).await?;
                    if data["type"] != "MEDIA_STATUS" { continue; }
                    let state = &data["status"][0];
                    if state["mediaSessionId"] != self.id { return Ok(SessionEnd::Stopped); }
                    if state["playerState"] == "IDLE" {
                        return idle_end(state);
                    }
                    last_status = Instant::now();
                    self.update(state);
                    report(self.status);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Subtitles;
    use reqwest::{Client, Method, StatusCode};
    use std::{fs, net::Ipv4Addr};

    #[test]
    fn only_a_finished_receiver_can_advance_the_queue() {
        for reason in ["CANCELLED", "INTERRUPTED", "UNKNOWN"] {
            assert_eq!(
                idle_end(&json!({"idleReason": reason})).unwrap(),
                SessionEnd::Stopped
            );
        }
        assert!(idle_end(&json!({"idleReason":"ERROR"})).is_err());
        assert_eq!(
            idle_end(&json!({"idleReason":"FINISHED"})).unwrap(),
            SessionEnd::Finished
        );
    }

    #[tokio::test]
    async fn embedded_stream_uses_one_pass_hls_at_resume() {
        let dir = tempfile::tempdir().unwrap();
        let ip = Ipv4Addr::LOCALHOST.into();
        let client = Client::builder().no_proxy().build().unwrap();
        for (file, text) in [("en.srt", "Hello"), ("sv.srt", "Hej")] {
            let cues = format!(
                "1\n00:00:05,100 --> 00:00:06,300\n{text}\n\n2\n00:00:45,100 --> 00:00:46,300\nLater\n"
            );
            fs::write(dir.path().join(file), cues).unwrap();
        }
        let video = dir.path().join("remote.mkv");
        let status = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"))
            .current_dir(dir.path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=128x72:rate=25:duration=50",
                "-i",
                "en.srt",
                "-i",
                "sv.srt",
                "-map",
                "0:v",
                "-map",
                "1:s",
                "-map",
                "2:s",
                "-c:v",
                "libx264",
                "-g",
                "25",
                "-c:s",
                "srt",
            ])
            .arg(&video)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let source = Relay::start(
            ip,
            ip,
            video.display().to_string(),
            "video/x-matroska",
            None,
        )
        .await
        .unwrap();
        let media = Media {
            video: "h264".into(),
            cache: dir.path().to_owned(),
            ..Default::default()
        };
        let c = Conversion {
            plan: media.plan(None).unwrap(),
            media,
            movie: Movie {
                source: source.movie.clone(),
                title: "Stream".into(),
                position: 4.,
                paused: false,
                subtitles: Some(Subtitles {
                    source: source.movie.clone(),
                    index: Some(2),
                    language: "sv".into(),
                    delay: 0.25,
                }),
            },
            vtt: None,
            _bridge: Some(source),
        };
        let job = timeout(Duration::from_secs(12), c.prepare(4.))
            .await
            .unwrap()
            .unwrap();
        let relay = c.relay(ip, ip, job, 4.).await.unwrap();
        let url = reqwest::Url::parse(&relay.movie).unwrap();
        let get = |path: &str| {
            let req = client.get(url.join(path).unwrap());
            async move {
                req.send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap()
                    .text()
                    .await
                    .unwrap()
            }
        };
        let master = get("master.m3u8").await;
        assert!(
            master.contains("LANGUAGE=\"sv\"")
                && master.contains("DEFAULT=YES")
                && master.contains("index_vtt.m3u8")
        );
        assert!(!master.contains(&c.movie.source));
        assert!(get("index.m3u8").await.contains("part000000.ts"));
        assert!(get("index_vtt.m3u8").await.contains("part000000.vtt"));
        let cue = get("part000000.vtt").await;
        assert!(
            cue.contains("MPEGTS:22500") && cue.contains("Hej") && !cue.contains("Hello"),
            "{cue}"
        );
        assert!(
            !load(&c.movie, &relay, HLS)
                .to_string()
                .contains("trackContentId")
        );
    }

    #[tokio::test]
    async fn converted_loopback_stream_can_start_mid_movie_with_webvtt() {
        let dir = tempfile::tempdir().unwrap();
        let ip = Ipv4Addr::LOCALHOST.into();
        let client = Client::builder().no_proxy().build().unwrap();
        for codec in ["mpeg4", "libx264"] {
            let video = dir.path().join(format!("{codec}.mkv"));
            let status = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"))
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x180:rate=24:duration=7",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=cl=5.1:r=48000:d=7",
                    "-c:v",
                    codec,
                    "-g",
                    "24",
                    "-c:a",
                    "ac3",
                ])
                .arg(&video)
                .status()
                .await
                .unwrap();
            assert!(status.success());
            let source = Relay::start(
                ip,
                ip,
                video.display().to_string(),
                "video/x-matroska",
                None,
            )
            .await
            .unwrap();
            let media = Media {
                video: if codec == "mpeg4" { "mpeg4" } else { "h264" }.into(),
                audio: Some("ac3".into()),
                channels: Some(6),
                height: 180,
                video_index: Some(0),
                audio_index: Some(1),
                cache: dir.path().to_owned(),
                ..Default::default()
            };
            let c = Conversion {
                plan: media.plan(None).unwrap(),
                media,
                movie: Movie {
                    source: source.movie.clone(),
                    title: "Test".into(),
                    position: 2.,
                    paused: false,
                    subtitles: Some(Subtitles {
                        source: "sv.srt".into(),
                        index: None,
                        delay: 0.,
                        language: "sv".into(),
                    }),
                },
                vtt: Some(b"WEBVTT\n\n00:01.000 --> 00:04.000\nHej!\n".to_vec()),
                _bridge: Some(source),
            };
            let job = c.prepare(2.).await.unwrap();
            let cache = job.dir.path().to_owned();
            let relay = c.relay(ip, ip, job, 2.).await.unwrap();
            let msg = load(&c.movie, &relay, HLS);
            assert_eq!(msg["currentTime"], 0);
            assert_eq!(msg["media"]["hlsVideoSegmentFormat"], "MPEG2_TS");
            assert!(!msg.to_string().contains(&c.movie.source));
            let list = client.get(&relay.movie).send().await.unwrap();
            assert_eq!(list.headers()["content-type"], HLS);
            let text = list.text().await.unwrap();
            assert!(text.starts_with("#EXTM3U") && text.contains("part000000.ts"));
            assert!(!text.contains("http:"));
            let url = reqwest::Url::parse(&relay.movie).unwrap();
            let chunk = client
                .get(url.join("part000000.ts").unwrap())
                .send()
                .await
                .unwrap();
            assert_eq!(chunk.headers()["access-control-allow-origin"], "*");
            assert_eq!(chunk.headers()["content-type"], "video/mp2t");
            let file = dir.path().join("check.ts");
            fs::write(&file, chunk.bytes().await.unwrap()).unwrap();
            let probe = tokio::process::Command::new(kinora_media::tool_path("ffprobe"))
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_name,pix_fmt,channels",
                ])
                .arg(file)
                .output()
                .await
                .unwrap();
            let streams = String::from_utf8(probe.stdout).unwrap();
            for property in [
                "codec_name=h264",
                "pix_fmt=yuv420p",
                "codec_name=aac",
                "channels=2",
            ] {
                assert!(streams.contains(property), "{streams}");
            }
            assert_eq!(
                client
                    .get(url.join("part000000.ts.tmp").unwrap())
                    .send()
                    .await
                    .unwrap()
                    .status(),
                StatusCode::NOT_FOUND
            );
            let subtitles = client
                .get(relay.captions.as_ref().unwrap())
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            assert!(subtitles.contains("00:00:00.000 --> 00:00:02.000\nHej!"));
            drop(relay);
            assert!(!cache.exists());
        }
    }

    #[tokio::test]
    async fn relay_casts_loopback_video_and_selected_subtitles_without_disclosing_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mp4");
        fs::write(&file, b"0123456789").unwrap();
        let ip = Ipv4Addr::LOCALHOST.into();
        // Stand in for kinora-torrent's HTTP endpoint, with a secret and ranges.
        let source = Relay::start(ip, ip, file.display().to_string(), "video/mp4", None)
            .await
            .unwrap();
        let mut movie = Movie {
            source: source.movie.clone(),
            title: "Film".into(),
            position: 15.5,
            paused: false,
            subtitles: Some(Subtitles {
                source: "film.srt".into(),
                index: None,
                delay: 0.,
                language: "sv".into(),
            }),
        };
        let vtt = b"WEBVTT\n\n00:01.000 --> 00:04.000\nHej!\n";
        let relay = Relay::start(
            ip,
            ip,
            movie.source.clone(),
            "video/mp4",
            Some(vtt.to_vec()),
        )
        .await
        .unwrap();
        let msg = load(&movie, &relay, "video/mp4");
        assert!(!msg.to_string().contains(&source.movie));
        assert_eq!(msg["media"]["contentId"], relay.movie);
        assert_eq!(msg["activeTrackIds"], json!([1]));
        assert_eq!(msg["currentTime"], 15.5);
        let track = &msg["media"]["tracks"][0];
        assert_eq!(track["type"], "TEXT");
        assert_eq!(track["language"], "sv");
        assert_eq!(track["trackId"], 1);
        let url = track["trackContentId"].as_str().unwrap();
        let client = Client::builder().no_proxy().build().unwrap();
        let preflight = client
            .request(Method::OPTIONS, &relay.movie)
            .send()
            .await
            .unwrap();
        assert_eq!(preflight.status(), StatusCode::NO_CONTENT);
        assert!(
            preflight.headers()["access-control-allow-headers"]
                .to_str()
                .unwrap()
                .contains("Range")
        );
        let head = client.head(&relay.movie).send().await.unwrap();
        assert_eq!(head.headers()["content-length"], "10");
        let range = client
            .get(&relay.movie)
            .header("Range", "bytes=3-5")
            .send()
            .await
            .unwrap();
        assert_eq!(range.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(range.headers()["content-range"], "bytes 3-5/10");
        assert_eq!(range.headers()["access-control-allow-origin"], "*");
        assert_eq!(range.text().await.unwrap(), "345");
        assert!(!relay.captions_requested());
        let sub = client.get(url).send().await.unwrap();
        assert!(relay.captions_requested());
        assert_eq!(sub.headers()["access-control-allow-origin"], "*");
        assert_eq!(sub.headers()["content-type"], "text/vtt; charset=utf-8");
        assert_eq!(sub.bytes().await.unwrap().as_ref(), vtt);
        let other = client
            .get(format!("{}/other", relay.movie))
            .send()
            .await
            .unwrap();
        assert_eq!(other.status(), StatusCode::NOT_FOUND);
        movie.subtitles = None;
        let msg = load(&movie, &source, "video/mp4");
        assert!(msg.get("activeTrackIds").is_none());
        assert!(msg["media"].get("tracks").is_none());
        drop(relay);
        tokio::task::yield_now().await;
        assert!(client.get(url).send().await.is_err());
    }
}
