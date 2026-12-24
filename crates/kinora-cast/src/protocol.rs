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

use crate::{Movie, relay::Relay};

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
            "LAUNCH_ERROR"
            | "LOAD_FAILED"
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
    Stop,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Status {
    pub position: f64,
    pub paused: bool,
    pub buffering: bool,
    pub volume: f64,
    pub muted: bool,
}

pub struct Session {
    channel: Channel,
    transport: String,
    relay: Relay,
    id: u64,
    pub status: Status,
}

impl Session {
    pub(crate) async fn start(
        address: Ipv4Addr,
        movie: &Movie,
        mime: &'static str,
        vtt: Option<Vec<u8>>,
    ) -> Result<Self> {
        let socket = timeout(Duration::from_secs(6), TcpStream::connect((address, 8009))).await??;
        let local = socket.local_addr()?.ip();
        // Receivers use self-signed certificates. Keep this connector private
        // to the chosen LAN device, never use it for the HTTP media source.
        let tls = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()?;
        let socket = TlsConnector::from(tls)
            .connect(&address.to_string(), socket)
            .await?;
        let mut channel = Channel {
            socket,
            buffer: vec![],
            request: 0,
        };
        let relay = Relay::start(local, address.into(), movie.source.clone(), mime, vtt).await?;
        let transport = channel.launch().await?;
        channel
            .send(&transport, MEDIA, load(movie, &relay, mime))
            .await?;
        let mut session = Self {
            channel,
            transport,
            relay,
            id: 0,
            status: Status {
                position: movie.position,
                paused: movie.paused,
                volume: 100.,
                ..Default::default()
            },
        };
        let mut ping = interval(Duration::from_secs(5));
        loop {
            let frame = tokio::select! {
                frame = session.channel.read() => frame?,
                _ = ping.tick() => {
                    session.channel.send(RECEIVER,HEARTBEAT,json!({"type":"PING"})).await?;
                    continue;
                }
            };
            let data = session.channel.receive(frame).await?;
            if data["type"] != "MEDIA_STATUS" {
                continue;
            }
            let state = &data["status"][0];
            if state["media"]["contentId"] != session.relay.movie
                && data["requestId"] != session.channel.request
            {
                continue;
            }
            ensure!(
                state["playerState"] != "IDLE",
                "Chromecast could not load this format"
            );
            session.id = state["mediaSessionId"]
                .as_u64()
                .context("Missing Cast session")?;
            session.update(state);
            if session.relay.captions.is_some()
                && !session.status.buffering
                && state["activeTrackIds"] != json!([1])
            {
                // Some firmware ignores activeTrackIds on the initial LOAD.
                session
                    .media(json!({"type":"EDIT_TRACKS_INFO","activeTrackIds":[1]}))
                    .await?;
            }
            return Ok(session);
        }
    }

    fn update(&mut self, state: &Value) {
        let s = &mut self.status;
        s.position = state["currentTime"].as_f64().unwrap_or(s.position);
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
        mut commands: mpsc::Receiver<Command>,
        mut report: impl FnMut(Status),
    ) -> Result<()> {
        let mut tick = interval(Duration::from_secs(1));
        let mut last_status = Instant::now();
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
                        Some(Command::Seek(t)) => json!({"type":"SEEK","currentTime":t.max(0.)}),
                        Some(Command::Volume(v)) => json!({"type":"SET_VOLUME","volume":{"level":(v/100.).clamp(0.,1.)}}),
                        Some(Command::Mute(v)) => json!({"type":"SET_VOLUME","volume":{"muted":v}}),
                        Some(Command::Stop) | None => {
                            self.media(json!({"type":"STOP"})).await?;
                            return Ok(());
                        }
                    };
                    self.media(data).await?;
                }
                _ = tick.tick() => {
                    ensure!(last_status.elapsed() < Duration::from_secs(20), "Chromecast stopped responding");
                    if self.relay.captions.is_some() && !self.relay.captions_requested()
                        && !self.status.paused && !self.status.buffering {
                        waiting += 1;
                        if waiting == 4 {
                            self.media(json!({"type":"EDIT_TRACKS_INFO","activeTrackIds":[1]})).await?;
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
                    if state["mediaSessionId"] != self.id { return Ok(()); }
                    if state["playerState"] == "IDLE" {
                        ensure!(state["idleReason"] != "ERROR", "Chromecast could not play this movie");
                        return Ok(());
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
