use std::{net::SocketAddrV4, time::Duration};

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
    receiver::{Capabilities, Link, NAMESPACE},
    relay::Relay,
    transcode::{self, HLS, Job, Plan, Preparation},
};

/// Retry a rejected or stalled media load in another format. Never retry
/// authentication, cancellation or an unreachable relay on a timeout.
#[derive(Debug)]
pub struct LoadRejected(Option<u64>);

impl LoadRejected {
    fn from_status(data: &Value) -> Self {
        // A receiver may include signed URLs in free-form error details.
        // Surface only the numeric Cast error code.
        Self(
            [
                &data["detailedErrorCode"],
                &data["customData"]["detailedErrorCode"],
                &data["error"]["detailedErrorCode"],
                &data["error"]["code"],
            ]
            .into_iter()
            .find_map(Value::as_u64),
        )
    }
}

impl std::fmt::Display for LoadRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chromecast could not load this format")?;
        if let Some(code) = self.0 {
            write!(f, " (Cast {code})")?;
        }
        Ok(())
    }
}

impl std::error::Error for LoadRejected {}

const RECEIVER: &str = "receiver-0";
pub(crate) const APP: &str = "CC1AD845"; // Google Default Media Receiver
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
    async fn open(
        address: SocketAddrV4,
        progress: &impl Fn(&'static str),
    ) -> Result<(Self, std::net::IpAddr, String)> {
        let (mut channel, local) = Self::connect(address, progress).await?;
        let transport = timeout(Duration::from_secs(10), channel.launch(APP, false))
            .await
            .context("Chromecast did not open the media receiver")??
            .context("Missing Cast transport")?;
        Ok((channel, local, transport))
    }

    async fn connect(
        address: SocketAddrV4,
        progress: &impl Fn(&'static str),
    ) -> Result<(Self, std::net::IpAddr)> {
        progress("connect");
        let socket = timeout(Duration::from_secs(6), TcpStream::connect(address))
            .await
            .context("Chromecast connection timed out. Check Wi-Fi and VPN settings.")?
            .context("Cannot connect to Chromecast. Check Wi-Fi and VPN settings.")?;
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
            TlsConnector::from(tls).connect(&address.ip().to_string(), socket),
        )
        .await
        .context("Chromecast handshake timed out")??;
        Ok((
            Self {
                socket,
                buffer: vec![],
                request: 0,
            },
            local,
        ))
    }

    async fn preparing<T>(&mut self, future: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::pin!(future);
        let mut ping = interval(Duration::from_secs(4));
        loop {
            tokio::select! {
                result = &mut future => return result,
                _ = ping.tick() => self.send(RECEIVER, HEARTBEAT, json!({"type":"PING"})).await?,
                frame = self.read() => {
                    // Respond even while waiting for the first torrent pieces.
                    self.receive(frame?).await?;
                }
            }
        }
    }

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
        .await
        .map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "Chromecast write timed out")
        })??;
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
            if self.socket.read_buf(&mut self.buffer).await? == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "Chromecast disconnected",
                )
                .into());
            }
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
            "LAUNCH_ERROR" => {
                bail!("Chromecast rejected the request ({})", data["type"]);
            }
            _ => {}
        }
        Ok(data)
    }

    async fn launch(&mut self, app_id: &str, rejoin: bool) -> Result<Option<String>> {
        self.send(RECEIVER, CONNECTION, json!({"type":"CONNECT"}))
            .await?;
        self.send(RECEIVER, CONTROL, json!({"type":"GET_STATUS"}))
            .await?;
        let mut launched = false;
        loop {
            let frame = self.read().await?;
            let data = self.receive(frame).await?;
            if matches!(data["type"].as_str(), Some("ERROR" | "INVALID_REQUEST")) {
                bail!("Chromecast could not start the media receiver");
            }
            if data["type"] != "RECEIVER_STATUS" {
                continue;
            }
            if let Some(id) = data["status"]["applications"]
                .as_array()
                .and_then(|apps| apps.iter().find(|app| app["appId"] == app_id))
                .and_then(|app| app["transportId"].as_str())
            {
                self.send(id, CONNECTION, json!({"type":"CONNECT"})).await?;
                return Ok(Some(id.to_string()));
            }
            if rejoin {
                return Ok(None);
            }
            if !launched {
                self.send(RECEIVER, CONTROL, json!({"type":"LAUNCH","appId":app_id}))
                    .await?;
                launched = true;
            }
        }
    }

    /// Require a versioned acknowledgement before revealing the relay URL.
    /// A registered ID can point to an older or unrelated Web Receiver.
    async fn hello(&mut self, transport: &str, link: &mut Link) -> Result<()> {
        self.send(
            transport,
            NAMESPACE,
            json!({"type":"HELLO","version":1,"nonce":link.nonce}),
        )
        .await?;
        loop {
            let frame = self.read().await?;
            let matched = frame.source == transport && frame.namespace == NAMESPACE;
            let msg = self.receive(frame).await?;
            if matched && msg["type"] == "READY" && msg["nonce"] == link.nonce {
                ensure!(msg["version"] == 1, "Unsupported Kinora Cast receiver");
                link.caps = Capabilities::parse(&msg);
                return Ok(());
            }
        }
    }

    async fn open_custom(
        address: SocketAddrV4,
        progress: &impl Fn(&'static str),
        link: &mut Link,
    ) -> Result<(Self, std::net::IpAddr, String)> {
        let (mut channel, local) = Self::connect(address, progress).await?;
        let transport = channel
            .launch(&link.receiver.app_id, false)
            .await?
            .context("Missing Cast transport")?;
        timeout(Duration::from_secs(4), channel.hello(&transport, link)).await??;
        Ok((channel, local, transport))
    }
}

fn autoplay(paused: bool, start: f64) -> bool {
    // Confirm nonzero seeks before PLAY on receivers that initially ignore currentTime.
    !paused && start <= 0.75
}

fn load(movie: &Movie, relay: &Relay, mime: &str) -> Value {
    let start = relay.job.as_ref().map_or(movie.position, |job| job.start);
    let mut request = json!({
        "type":"LOAD", "autoplay":autoplay(movie.paused, start), "currentTime":start,
        "media": {
            "contentId":relay.movie, "contentType":mime, "streamType":"BUFFERED",
            "metadata":{"metadataType":1,"title":movie.title}
        }
    });
    if mime == HLS {
        // The serialized CAF enum values are lowercase (not the JS keys).
        let mp4 = relay.job.as_ref().is_some_and(|job| job.fmp4);
        request["media"]["hlsSegmentFormat"] = json!(if mp4 { "fmp4" } else { "ts" });
        request["media"]["hlsVideoSegmentFormat"] = json!(if mp4 { "fmp4" } else { "mpeg2_ts" });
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
    Audio(i64),
    Quality(crate::Quality),
    Stop,
}

#[derive(Debug, PartialEq)]
pub enum SessionEnd {
    Stopped,
    Finished,
    Quality(crate::Quality),
    Subtitle(Option<i64>),
    Audio(i64),
}

fn at_start(time: f64, expected: f64, paused: bool) -> bool {
    // A delayed PLAYING report may have advanced while in flight. A
    // paused picture should already be at the exact requested scene.
    let ahead = if paused { 0.75 } else { 3. };
    (expected - 0.75..=expected + ahead).contains(&time)
}

fn matching_load<'a>(
    data: &'a Value,
    request: u64,
    session: u64,
    url: &str,
) -> Result<Option<&'a Value>> {
    let Some(states) = data["status"].as_array() else {
        return Ok(None);
    };
    for state in states {
        let id = state["mediaSessionId"].as_u64();
        let content = state["media"]["contentId"].as_str();
        if content.is_some_and(|value| value != url) || (session != 0 && id != Some(session)) {
            continue;
        }
        if session == 0 && content.is_none() && data["requestId"] != request {
            continue;
        }
        match state["playerState"].as_str() {
            Some("IDLE") => match state["idleReason"].as_str() {
                Some("ERROR") => return Err(LoadRejected::from_status(state).into()),
                Some("FINISHED") | None if session != 0 => {
                    return Err(LoadRejected::from_status(state).into());
                }
                Some("CANCELLED" | "INTERRUPTED") if session != 0 => {
                    bail!("Chromecast stopped loading the video")
                }
                _ => continue,
            },
            Some("PLAYING" | "PAUSED" | "BUFFERING" | "LOADING") if id.is_some() => {
                return Ok(Some(state));
            }
            _ => continue,
        }
    }
    Ok(None)
}

/// If we missed the acknowledgement for LOAD, only the receiver
/// echoing our private URL can establish which session belongs to us.
fn rejoin_id(state: &Value, current: u64, url: &str) -> Option<u64> {
    let id = state["mediaSessionId"].as_u64().filter(|id| *id != 0)?;
    let content = state["media"]["contentId"].as_str();
    if current == 0 {
        return (content == Some(url)).then_some(id);
    }
    (id == current && content.is_none_or(|value| value == url)).then_some(id)
}

fn idle_end(state: &Value, position: f64, duration: Option<f64>) -> Result<SessionEnd> {
    match state["idleReason"].as_str() {
        Some("ERROR") => Err(LoadRejected::from_status(state).into()),
        None => bail!("The TV stopped without reporting a reason. Your position is saved."),
        // A truncated input can produce a valid ENDLIST and a FINISHED
        // response minutes before the actual end. Preserve the checkpoint.
        Some("FINISHED") if duration.is_some_and(|end| end - position > 10.) => {
            Err(LoadRejected::from_status(state))
                .context("Chromecast stopped before the end of the video")
        }
        Some("FINISHED") => Ok(SessionEnd::Finished),
        _ => Ok(SessionEnd::Stopped),
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Status {
    pub position: f64,
    pub paused: bool,
    pub buffering: bool,
    /// Playable media on this sender beyond the last confirmed picture.
    pub ready_seconds: Option<f64>,
    pub recovering: bool,
    /// Rebinding the control socket leaves the running video untouched.
    pub reconnecting: bool,
    pub route_change: Option<(&'static str, crate::Quality)>,
    pub volume: f64,
    pub muted: bool,
    /// One notification per load when the receiver ignores selected text.
    pub subtitle_warning: bool,
}

fn reduce_on_stall(quality: crate::Quality, height: Option<u32>, copy: bool, ready: f64) -> bool {
    quality == crate::Quality::Auto
        && if copy {
            // Encoding cannot fix a source that is itself starved.
            ready >= 4.
        } else {
            height.is_some_and(|h| h > 720)
        }
}

struct PlaybackClock {
    position: f64,
    changed: Instant,
}

impl PlaybackClock {
    fn new(position: f64) -> Self {
        Self {
            position,
            changed: Instant::now(),
        }
    }

    fn frozen_for(&mut self, status: Status, reported_at: Instant) -> Duration {
        if status.paused || (status.position - self.position).abs() >= 0.1 {
            self.position = status.position;
            self.changed = reported_at;
        }
        reported_at.saturating_duration_since(self.changed)
    }
}

pub(crate) struct Conversion {
    pub movie: Movie,
    pub media: Media,
    pub plan: Plan,
    pub vtt: Option<Vec<u8>>,
    pub _bridge: Option<Relay>,
}

impl Conversion {
    fn adapt(&mut self, caps: Capabilities) -> Result<()> {
        if self.media.quality != crate::Quality::Auto {
            return Ok(());
        }
        self.media.extra_reserve = caps.slow();
        if caps.lower() && self.media.height > 720 || self.media.height > i64::from(caps.height) {
            // The server can switch to its adaptive ladder without trying
            // the original first. The on-device relay has its own encoder.
            if self.media.copy_only {
                return Err(LoadRejected(None).into());
            }
            self.plan.height = Some(if caps.lower() { 720 } else { 1080 });
            self.plan.encode_audio = true;
        }
        Ok(())
    }

    async fn prepare(&self, offset: f64) -> Result<Job> {
        timeout(Duration::from_secs(24), async {
            let mut plan = self.plan;
            let mut planar = false;
            // Adapting a compatible original to a slow screen must not
            // introduce a hard dependency on a working hardware encoder.
            let mut original = (plan.height.is_some()
                && self.media.quality == crate::Quality::Auto)
                .then(|| self.media.plan(None))
                .flatten()
                .filter(|p| p.height.is_none());
            let mut tried_original = false;
            loop {
                let mut job = match Job::start(&self.movie, &self.media, plan, offset, planar).await
                {
                    Ok(job) => job,
                    Err(_) if original.is_some() => {
                        plan = original.take().unwrap();
                        tried_original = true;
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                match job.ready().await {
                    Ok(Preparation::Ready) => return Ok(job),
                    Ok(Preparation::UnevenKeyframes) => plan.fmp4 = true,
                    // If stream copy fails before the first segment, retry
                    // with a full encode and the same playback position.
                    Err(_) if plan.height.is_none() && !self.media.copy_only && !tried_original => {
                        plan = Plan {
                            height: Some(if self.media.height <= 720 { 720 } else { 1080 }),
                            encode_audio: true,
                            fmp4: false,
                        };
                    }
                    // MediaCodec encoders differ in accepted YUV layouts.
                    Err(_) if cfg!(target_os = "android") && !planar => planar = true,
                    Err(_) if original.is_some() => {
                        plan = original.take().unwrap();
                        tried_original = true;
                    }
                    Err(error) => return Err(error),
                }
                job.stop().await;
            }
        })
        .await
        .context("Timed out converting the video for Chromecast")?
    }

    async fn restart(&mut self, offset: f64, reduce_quality: bool) -> Result<Job> {
        // Avoid retrying the same long GOP or overloaded 1080p encoder.
        if reduce_quality && !self.media.copy_only {
            let previous = self.plan;
            self.plan = Plan {
                height: Some(720),
                encode_audio: true,
                fmp4: false,
            };
            if let Ok(Ok(job)) = timeout(Duration::from_secs(6), self.prepare(offset)).await {
                if !job.copy {
                    self.media.quality = crate::Quality::Mobile;
                }
                return Ok(job);
            }
            self.plan = previous;
        }
        self.prepare(offset).await
    }

    async fn relay(
        &self,
        local: std::net::IpAddr,
        peer: std::net::IpAddr,
        job: Job,
    ) -> Result<Relay> {
        let vtt = self
            .vtt
            .as_deref()
            .map(|bytes| transcode::captions(bytes, job.offset));
        Relay::hls(local, peer, job, vtt).await
    }
}

enum Delivery {
    Direct(Value),
    Segmented(Box<Conversion>),
}

pub struct Session {
    link: Option<Link>,
    // Absolute end on the same timeline as Status.position. A seek or a
    // stale sample must never grant the next episode permission to prefetch.
    buffered: Option<(Instant, f64)>,
    address: SocketAddrV4,
    duration: Option<f64>,
    delivery: Delivery,
    offset: f64,
    channel: Channel,
    transport: String,
    relay: Relay,
    id: u64,
    load_request: u64,
    text_track: Option<u64>,
    pub status: Status,
}

impl Session {
    /// Actual route after negotiation and any initial format fallback.
    pub fn route(&self) -> &'static str {
        match &self.relay.job {
            Some(job) if job.copy => "remux",
            Some(_) => "encode",
            None if self.relay.is_server_backed() => "server",
            None => "direct",
        }
    }

    pub fn effective_quality(&self, requested: crate::Quality) -> crate::Quality {
        match &self.delivery {
            Delivery::Segmented(c) => c.media.quality,
            Delivery::Direct(_) => requested,
        }
    }

    /// Only try the compatibility rendition once, including errors reported
    /// after a few frames or when resuming an initially paused session.
    pub fn can_retry_format(&self) -> bool {
        !matches!(
            &self.delivery,
            Delivery::Segmented(c) if c.media.quality == crate::Quality::Mobile
        )
    }

    pub(crate) async fn start(
        address: SocketAddrV4,
        movie: &Movie,
        mime: &'static str,
        vtt: Option<Vec<u8>>,
        mut conversion: Option<Conversion>,
        duration: Option<f64>,
        progress: impl Fn(&'static str),
    ) -> Result<Self> {
        let offset = if conversion.is_some() {
            movie.position.max(0.)
        } else {
            0.
        };
        // Stock receivers still start concurrently with FFmpeg. For an
        // opted-in receiver, first choose the automatic profile from its
        // display and network capabilities. Never override an explicit size.
        let receiver = movie.receiver.validated(duration);
        let mut link = None;
        let mut connected = None;
        if receiver.enabled() {
            let mut custom = Link::new(receiver)?;
            if let Ok(Ok(connection)) = timeout(
                Duration::from_secs(14),
                Channel::open_custom(address, &progress, &mut custom),
            )
            .await
            {
                if let Some(c) = &mut conversion {
                    c.adapt(custom.caps)?;
                }
                connected = Some(connection);
                link = Some(custom);
            } else {
                progress("default-receiver");
            }
        }
        let open = async {
            match connected {
                Some(connection) => Ok(connection),
                None => Channel::open(address, &progress).await,
            }
        };
        let prepare = async {
            match &conversion {
                Some(c) => {
                    // This work overlaps connection setup. Time it independently
                    // and report the actual route after any compatibility retry.
                    progress("prepare-start");
                    let job = c.prepare(offset).await?;
                    progress(if job.copy {
                        "remux-ready"
                    } else {
                        "encode-ready"
                    });
                    Ok(Some(job))
                }
                None => Ok::<_, anyhow::Error>(None),
            }
        };
        let ((mut channel, local, transport), job) = {
            tokio::pin!(open, prepare);
            tokio::select! {
                ready = &mut prepare => {
                    let job = ready?;
                    (open.await?, job)
                }
                ready = &mut open => {
                    let mut receiver = ready?;
                    if conversion.is_some() {
                        progress("video");
                    }
                    let job = receiver.0.preparing(prepare).await?;
                    (receiver, job)
                }
            }
        };
        let peer = (*address.ip()).into();
        let relay = if let (Some(c), Some(job)) = (&conversion, job) {
            c.relay(local, peer, job).await?
        } else if mime == HLS {
            Relay::server(movie.source.clone(), movie.subtitles.is_some())
        } else {
            Relay::start(local, peer, movie.source.clone(), mime, vtt).await?
        };
        progress("load");
        let request = load(movie, &relay, mime);
        let mut outgoing = request.clone();
        if let Some(custom) = &link {
            custom.decorate(&mut outgoing, relay.job.as_ref().map_or(0., |j| j.offset));
        }
        channel.send(&transport, MEDIA, outgoing).await?;
        let delivery = match conversion {
            Some(c) => Delivery::Segmented(Box::new(c)),
            None => Delivery::Direct(request.clone()),
        };
        let mut session = Self {
            link,
            buffered: None,
            address,
            duration,
            offset: relay.job.as_ref().map_or(0., |j| j.offset),
            delivery,
            channel,
            transport,
            relay,
            id: 0,
            load_request: 0,
            text_track: None,
            status: Status {
                position: movie.position,
                paused: movie.paused,
                volume: 100.,
                ..Default::default()
            },
        };
        if session.link.is_some() {
            session.text_track = session.relay.captions.as_ref().map(|_| 1);
            // A custom player can launch successfully but fail to play the
            // format. Reuse the same relay, grant and requested scene once.
            match timeout(Duration::from_secs(18), session.confirm_load()).await {
                Ok(Ok(())) => return Ok(session),
                Ok(Err(e)) if !e.is::<LoadRejected>() => return Err(e),
                _ => {}
            }
            progress("default-receiver");
            let (mut channel, _, transport) = Channel::open(address, &progress).await?;
            channel.send(&transport, MEDIA, request).await?;
            session.channel = channel;
            session.transport = transport;
            session.link = None;
            session.status.position = movie.position;
            session.status.paused = movie.paused;
        }
        session.wait_for_load().await?;
        Ok(session)
    }

    async fn wait_for_load(&mut self) -> Result<()> {
        self.id = 0;
        self.text_track = self.relay.captions.as_ref().map(|_| 1);
        let result = timeout(Duration::from_secs(25), self.confirm_load()).await;
        let result_timed_out = result.is_err();
        let error = match result {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(err)) if !err.is::<LoadRejected>() => return Err(err),
            Ok(Err(err)) => err,
            Err(_) => LoadRejected(None).into(),
        };
        if self.id != 0 {
            let _ = self.media(json!({"type":"STOP"})).await;
        }
        // Wait for FFmpeg to release the Android encoder before another
        // rendition opens it. Dropping the child only queues termination.
        if let Some(job) = self.relay.job.as_mut() {
            job.stop().await;
        }
        // An explicit rejection can happen before the first HTTP request.
        // Preserve the typed error so Auto can still try a different format.
        if self.relay.is_server_backed() {
            bail!("The TV could not load video from the paired server");
        }
        if !self.relay.contacted() {
            let hint = "No media request reached Kinora. Allow local network access in your VPN and check Wi-Fi client isolation.";
            if result_timed_out {
                bail!(hint);
            }
            return Err(error.context(hint));
        }
        let stage = if self.relay.video_requested() {
            "The TV requested video but playback did not start"
        } else {
            "The TV contacted Kinora but did not fetch video"
        };
        let detail = format!("{stage}. {error}");
        Err(error.context(detail))
    }

    fn for_load(&self, data: &Value) -> bool {
        data["requestId"]
            .as_u64()
            .is_none_or(|id| id == self.load_request || id == 0)
    }

    async fn confirm_load(&mut self) -> Result<()> {
        self.load_request = self.channel.request;
        let paused = self.status.paused;
        let expected = (self.status.position - self.offset).max(0.);
        match self.await_start(paused, expected).await {
            Err(error) if error.is::<std::io::Error>() => {
                match timeout(Duration::from_secs(8), self.rejoin()).await {
                    Ok(Ok(None)) => self.await_start(paused, expected).await,
                    Ok(Ok(Some(_))) => bail!("Chromecast stopped loading the video"),
                    Ok(Err(err)) if err.is::<LoadRejected>() => Err(err),
                    _ => Err(error),
                }
            }
            result => result,
        }
    }

    async fn await_start(&mut self, paused: bool, expected: f64) -> Result<()> {
        let mut tick = interval(Duration::from_millis(300));
        let mut count = 0u32;
        let mut first_playing = None;
        let mut enabled = None;
        let mut resumed = false;
        let verify = self
            .relay
            .job
            .as_ref()
            .map_or(expected > 0.75, |j| j.vod.is_some());
        let mut corrected = None;
        loop {
            let frame = tokio::select! {
                frame=self.channel.read()=>frame?,
                _=tick.tick()=>{
                    if let Some(job)=self.relay.job.as_mut(){job.check()?;}
                    if count.is_multiple_of(16){
                        self.channel.send(RECEIVER,HEARTBEAT,json!({"type":"PING"})).await?;
                    }
                    count+=1;
                    if self.id!=0 {
                        self.media(json!({"type":"GET_STATUS"})).await?;
                    } else if count.is_multiple_of(3) {
                        self.channel.send(&self.transport,MEDIA,json!({"type":"GET_STATUS"})).await?;
                    }
                    continue;
                }
            };
            let media_frame = frame.namespace == MEDIA && frame.source == self.transport;
            let data = self.channel.receive(frame).await?;
            if !media_frame {
                continue;
            }
            // Priming and track commands can race the receiver's initial
            // state. A rejection of one of those is not a rejected LOAD.
            let for_load = self.for_load(&data);
            match data["type"].as_str() {
                Some("LOAD_FAILED" | "ERROR" | "INVALID_REQUEST" | "INVALID_PLAYER_STATE")
                    if for_load =>
                {
                    return Err(LoadRejected::from_status(&data).into());
                }
                Some("LOAD_CANCELLED") if for_load => bail!("Chromecast cancelled the load"),
                _ => {}
            }
            if data["type"] != "MEDIA_STATUS" {
                continue;
            }
            let Some(state) = matching_load(&data, self.load_request, self.id, &self.relay.movie)?
            else {
                continue;
            };
            self.id = state["mediaSessionId"]
                .as_u64()
                .context("Missing Cast session")?;
            self.update(state);
            if self.status.buffering {
                continue;
            }
            if verify && first_playing.is_none() {
                let Some(time) = state["currentTime"].as_f64() else {
                    continue;
                };
                if !at_start(time, expected, self.status.paused) {
                    if let Some(sent) = corrected {
                        if Instant::now().duration_since(sent) > Duration::from_secs(5) {
                            return Err(LoadRejected(None))
                                .context("TV did not resume at the requested time");
                        }
                    } else {
                        // One absolute seek only. Never chase a moving clock in steps.
                        self.media(json!({"type":"SEEK","currentTime":expected,
                            "resumeState":"PLAYBACK_PAUSE"}))
                            .await?;
                        corrected = Some(Instant::now());
                        first_playing = None;
                    }
                    continue;
                }
            }
            if let Some(id) = self.text_track
                && !self.relay.captions_requested()
                && enabled != Some(id)
                && !state["activeTrackIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|t| t == id))
            {
                self.media(json!({"type":"EDIT_TRACKS_INFO","activeTrackIds":[id]}))
                    .await?;
                enabled = Some(id);
            }
            if self.status.paused {
                if paused {
                    return Ok(());
                }
                if !resumed {
                    self.media(json!({"type":"PLAY"})).await?;
                    resumed = true;
                }
                continue;
            }
            if paused {
                if !resumed {
                    self.media(json!({"type":"PAUSE"})).await?;
                    resumed = true;
                }
                continue;
            }
            // BUFFERING, or even PLAYING at a fixed time, may be followed
            // by IDLE/ERROR. Keep the relay and auto fallback alive until
            // the receiver actually fetches video and advances its clock.
            if let Some(time) = state["currentTime"].as_f64() {
                let initial = *first_playing.get_or_insert(time);
                if (self.relay.is_server_backed() || self.relay.video_requested())
                    && time > initial + 0.05
                {
                    return Ok(());
                }
            }
        }
    }

    fn target(&self, seconds: f64) -> f64 {
        seconds
            .max(0.)
            .min(self.duration.map_or(f64::MAX, |d| (d - 0.1).max(0.)))
    }

    async fn seek_video(&mut self, target: f64) -> Result<()> {
        self.buffered = None;
        self.status.ready_seconds = None;
        let native = match &self.relay.job {
            Some(job) => job.cached(self.status.position, target).await,
            None => true,
        };
        if native {
            self.media(json!({"type":"SEEK","currentTime":target-self.offset,
                "resumeState":if self.status.paused { "PLAYBACK_PAUSE" } else { "PLAYBACK_START" }})).await?;
            match timeout(Duration::from_secs(3), self.confirm_seek(target)).await {
                Ok(Ok(true)) => return Ok(()),
                Ok(Err(err)) if !err.is::<LoadRejected>() => return Err(err),
                _ => {}
            }
        }
        self.reload_at(target, false).await
    }

    async fn confirm_seek(&mut self, target: f64) -> Result<bool> {
        let request = self.channel.request;
        let mut tick = interval(Duration::from_millis(350));
        loop {
            let frame = tokio::select! {
                frame=self.channel.read()=>frame?,
                _=tick.tick()=>{
                    self.media(json!({"type":"GET_STATUS"})).await?;
                    continue;
                }
            };
            let media_frame = frame.namespace == MEDIA && frame.source == self.transport;
            let data = self.channel.receive(frame).await?;
            if !media_frame {
                continue;
            }
            if data["requestId"] == request
                && matches!(data["type"].as_str(), Some("ERROR" | "INVALID_REQUEST"))
            {
                return Ok(false);
            }
            if data["type"] != "MEDIA_STATUS" {
                continue;
            }
            let Some(state) = matching_load(&data, request, self.id, &self.relay.movie)? else {
                continue;
            };
            let paused = state["playerState"] == "PAUSED";
            if (paused || state["playerState"] == "PLAYING")
                && state["currentTime"]
                    .as_f64()
                    .is_some_and(|t| at_start(self.offset + t, target, paused))
            {
                self.update(state);
                return Ok(true);
            }
        }
    }

    async fn reload_at(&mut self, position: f64, reduce_quality: bool) -> Result<()> {
        self.buffered = None;
        let target = self.target(position);
        let mut msg = match &mut self.delivery {
            Delivery::Direct(request) => {
                let mut msg = request.clone();
                self.relay.renew(self.channel.request);
                msg["media"]["contentId"] = json!(self.relay.movie);
                msg["currentTime"] = json!(target);
                msg
            }
            Delivery::Segmented(c) => {
                let socket = self.channel.socket.get_ref().get_ref().get_ref();
                let local = socket.local_addr()?.ip();
                let peer = socket.peer_addr()?.ip();
                // Release the hardware encoder before acquiring it again.
                if let Some(mut job) = self.relay.job.take() {
                    job.stop().await;
                }
                let job = self
                    .channel
                    .preparing(c.restart(target, reduce_quality))
                    .await?;
                self.offset = job.offset;
                self.relay = c.relay(local, peer, job).await?;
                load(&c.movie, &self.relay, HLS)
            }
        };
        self.status.position = target;
        let start = msg["currentTime"].as_f64().unwrap_or_default();
        msg["autoplay"] = json!(autoplay(self.status.paused, start));
        if let Some(link) = &self.link {
            link.decorate(&mut msg, self.offset);
        }
        self.channel.send(&self.transport, MEDIA, msg).await?;
        self.wait_for_load().await
    }

    fn update(&mut self, state: &Value) {
        // The receiver assigns IDs for in-manifest HLS tracks. Never
        // assume track 1 is text (it may be the audio rendition).
        if (self.relay.is_server_backed() && self.relay.captions.is_none()
            || self
                .relay
                .job
                .as_ref()
                .is_some_and(|j| j.embedded.is_some()))
            && let Some(id) = state["media"]["tracks"]
                .as_array()
                .and_then(|tracks| tracks.iter().find(|t| t["type"] == "TEXT"))
                .and_then(|t| t["trackId"].as_u64())
        {
            self.text_track = Some(id);
        }
        let s = &mut self.status;
        s.buffering = matches!(state["playerState"].as_str(), Some("BUFFERING" | "LOADING"));
        // Some receivers reset currentTime while rebuffering. A zero here
        // would both suspend the producer and erase the resume point.
        if !s.buffering
            && let Some(time) = state["currentTime"].as_f64()
        {
            s.position = self.offset + time;
        }
        if !s.buffering {
            s.paused = state["playerState"] == "PAUSED";
        }
        let produced = self
            .relay
            .job
            .as_ref()
            .map(|job| (job.ready_until - (s.position - self.offset)).max(0.));
        s.ready_seconds = self
            .buffered
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(6))
            .map(|(_, end)| (end - s.position).max(0.))
            .map(|ready| ready.min(produced.unwrap_or(ready)))
            .or(produced);
        if let Some(v) = state["volume"]["level"].as_f64() {
            s.volume = v * 100.;
        }
        s.muted = state["volume"]["muted"].as_bool().unwrap_or(s.muted);
    }

    async fn media(&mut self, mut data: Value) -> Result<()> {
        data["mediaSessionId"] = json!(self.id);
        self.channel.send(&self.transport, MEDIA, data).await
    }

    // Keep the last frame on screen while the owner opens another track.
    // Acknowledge the final position, preserving the user's play intent.
    async fn pause_for_switch(&mut self) -> Result<()> {
        let intent = self.status.paused;
        let checkpoint = self.status.position;
        // Never start a replacement LOAD on the strength of a timed-out
        // PAUSE. The receiver may have switched to someone else's media.
        match timeout(Duration::from_secs(2), self.confirm_pause()).await {
            Ok(Ok(())) => (),
            Ok(Err(e)) if !e.is::<std::io::Error>() && !e.is::<native_tls::Error>() => {
                return Err(e);
            }
            _ => {
                let current = timeout(Duration::from_secs(8), self.rejoin()).await;
                ensure!(
                    matches!(current, Ok(Ok(None))) && self.status.paused && !self.status.buffering,
                    "The TV did not confirm the pause. Check the TV before continuing on this device."
                );
            }
        }
        if (self.status.position - checkpoint).abs() > 3. {
            self.status.position = checkpoint;
        }
        self.status.paused = intent;
        Ok(())
    }

    async fn confirm_pause(&mut self) -> Result<()> {
        self.media(json!({"type":"PAUSE"})).await?;
        loop {
            let frame = self.channel.read().await?;
            let media = frame.namespace == MEDIA && frame.source == self.transport;
            let data = self.channel.receive(frame).await?;
            if !media || data["requestId"] != self.channel.request {
                continue;
            }
            let state = data["status"]
                .as_array()
                .and_then(|list| {
                    list.iter().find(|s| {
                        s["mediaSessionId"] == self.id
                            && s["media"]["contentId"]
                                .as_str()
                                .is_none_or(|url| url == self.relay.movie)
                    })
                })
                .context("The TV is no longer playing this video")?;
            ensure!(state["playerState"] != "IDLE", "Playback stopped on the TV");
            if state["playerState"] == "PAUSED" {
                self.update(state);
                return Ok(());
            }
        }
    }

    // Closing a TCP socket with unread status messages can send a reset
    // while the receiver is still writing its last response. Bound the
    // drain for receivers which close silently or do not acknowledge STOP.
    async fn stop_receiver(&mut self) -> Result<()> {
        self.media(json!({"type":"STOP"})).await?;
        let _ = timeout(Duration::from_millis(750), async {
            while let Ok(frame) = self.channel.read().await {
                let media = frame.namespace == MEDIA && frame.source == self.transport;
                let Ok(data) = self.channel.receive(frame).await else {
                    break;
                };
                if media
                    && data["type"] == "MEDIA_STATUS"
                    && (data["requestId"] == self.channel.request
                        || data["status"].as_array().is_some_and(|s| {
                            s.iter().all(|x| {
                                x["mediaSessionId"] != self.id || x["playerState"] == "IDLE"
                            })
                        }))
                {
                    break;
                }
            }
        })
        .await;
        Ok(())
    }

    /// Keep a single owner of the socket. When the player replaces the
    /// movie, dropping its command sender stops only this mediaSessionId.
    pub async fn run(
        self,
        commands: &mut mpsc::Receiver<Command>,
        report: impl FnMut(Status),
    ) -> Result<SessionEnd> {
        self.run_until(commands, std::future::pending(), report)
            .await
    }

    pub async fn run_until(
        mut self,
        commands: &mut mpsc::Receiver<Command>,
        cancelled: impl Future<Output = ()>,
        report: impl FnMut(Status),
    ) -> Result<SessionEnd> {
        let result = tokio::select! {
            _ = cancelled => {
                if self.id != 0 {
                    let _ = self.stop_receiver().await;
                }
                Ok(SessionEnd::Stopped)
            }
            result = self.playback(commands, report) => result,
        };
        if let Some(job) = self.relay.job.as_mut() {
            job.stop().await;
        }
        result
    }

    // The control connection is independent of the media relay. Keep
    // serving the movie while reconnecting to the same receiver session.
    async fn rejoin(&mut self) -> Result<Option<SessionEnd>> {
        // Both callers bound the entire recovery to eight seconds. A Wi-Fi
        // interruption can outlast the first TCP or status request. Only
        // retry transport errors, never a changed session or a media error.
        let mut delay = 200;
        loop {
            // A half-open socket must not consume the entire retry window.
            match timeout(Duration::from_secs(2), self.rejoin_once()).await {
                Err(_) => (),
                Ok(Err(e)) if e.is::<std::io::Error>() || e.is::<native_tls::Error>() => (),
                Ok(result) => return result,
            }
            tokio::time::sleep(Duration::from_millis(delay)).await;
            delay = (delay * 2).min(1000);
        }
    }

    async fn rejoin_once(&mut self) -> Result<Option<SessionEnd>> {
        let (mut channel, _) = Channel::connect(self.address, &|_| {}).await?;
        let app_id = self.link.as_ref().map_or(APP, |link| &link.receiver.app_id);
        let Some(transport) = channel.launch(app_id, true).await? else {
            return Ok(Some(SessionEnd::Stopped));
        };
        let moved = transport != self.transport;
        channel.request = self.channel.request;
        channel
            .send(&transport, MEDIA, json!({"type":"GET_STATUS"}))
            .await?;
        loop {
            let frame = channel.read().await?;
            let media_frame = frame.namespace == MEDIA && frame.source == transport;
            let data = channel.receive(frame).await?;
            if !media_frame || data["type"] != "MEDIA_STATUS" {
                continue;
            }
            let Some((id, state)) = data["status"].as_array().and_then(|list| {
                list.iter().find_map(|state| {
                    // A renewed Cast transport can keep the existing media.
                    // A recycled mediaSessionId on its own is insufficient.
                    if moved && state["media"]["contentId"] != self.relay.movie {
                        return None;
                    }
                    rejoin_id(state, self.id, &self.relay.movie).map(|id| (id, state))
                })
            }) else {
                if data["requestId"] != channel.request {
                    continue;
                }
                return Ok(Some(SessionEnd::Stopped));
            };
            if state["playerState"] == "IDLE" {
                return idle_end(state, self.status.position, self.duration).map(Some);
            }
            if let Some(link) = &mut self.link {
                channel.hello(&transport, link).await?;
            }
            self.transport = transport;
            self.channel = channel;
            self.id = id;
            self.buffered = None;
            self.update(state);
            return Ok(None);
        }
    }

    // Only the matching receiver's own clock or an explicit media error
    // can trigger a restart. Missing control messages use rejoin() instead.
    async fn restart_confirmed(&mut self, report: &mut impl FnMut(Status)) -> Result<()> {
        let position = self.status.position;
        let reduce = match (&self.delivery, &self.relay.job) {
            (Delivery::Segmented(c), Some(job)) => reduce_on_stall(
                c.media.quality,
                c.plan.height,
                job.copy,
                job.ready_until - (position - self.offset),
            ),
            _ => false,
        };
        if matches!(&self.delivery, Delivery::Segmented(c) if c.media.copy_only) {
            // Return to the owner, which can reopen its
            // encoded playlist at this absolute playhead.
            return Err(LoadRejected(None)).context("Original video stalled");
        }
        self.status.buffering = true;
        self.status.ready_seconds = None;
        report(Status {
            recovering: true,
            ..self.status
        });
        timeout(Duration::from_secs(60), self.reload_at(position, reduce))
            .await
            .context("Chromecast could not restart at the saved position")??;
        report(Status {
            route_change: Some((self.route(), self.effective_quality(crate::Quality::Auto))),
            ..self.status
        });
        Ok(())
    }

    async fn playback(
        &mut self,
        commands: &mut mpsc::Receiver<Command>,
        mut report: impl FnMut(Status),
    ) -> Result<SessionEnd> {
        let mut tick = interval(Duration::from_secs(1));
        let mut last_status = Instant::now();
        let mut clock = PlaybackClock::new(self.status.position);
        let mut recovered_at = None;
        let mut rejoins = std::collections::VecDeque::<Instant>::new();
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut count = 0u32;
        let mut waiting = 0;
        enum Event {
            Command(Option<Command>),
            Tick,
            Message {
                media: bool,
                custom: bool,
                data: Value,
            },
        }
        loop {
            let limit = if self.status.paused { 20 } else { 8 };
            let event = tokio::select! {
                command = commands.recv() => Ok(Event::Command(command)),
                _ = tick.tick() => {
                    if last_status.elapsed() < Duration::from_secs(limit) {
                        // A broken connection can surface on a write before
                        // the next read. Recover from either direction.
                        async {
                            if count.is_multiple_of(5) {
                                self.channel.send(RECEIVER, HEARTBEAT, json!({"type":"PING"})).await?;
                            }
                            self.media(json!({"type":"GET_STATUS"})).await?;
                            Ok(Event::Tick)
                        }.await
                    } else {
                        Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut, "Chromecast stopped responding"
                        ).into())
                    }
                }
                frame = self.channel.read() => match frame {
                    Ok(frame) => {
                        let media = frame.namespace == MEDIA && frame.source == self.transport;
                        let custom = self.link.is_some() && frame.namespace == NAMESPACE && frame.source == self.transport;
                        self.channel.receive(frame).await.map(|data| Event::Message { media, custom, data })
                    }
                    Err(error) => Err(error),
                },
            };
            // Tolerate repeated short outages, but bound reconnect loops
            // against a receiver that immediately closes every connection.
            while rejoins
                .front()
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(60))
            {
                rejoins.pop_front();
            }
            let event = match event {
                Ok(event) => event,
                Err(error)
                    if rejoins.len() < 3
                        && (error.is::<std::io::Error>() || error.is::<native_tls::Error>()) =>
                {
                    report(Status {
                        buffering: true,
                        recovering: true,
                        reconnecting: true,
                        ..self.status
                    });
                    match timeout(Duration::from_secs(8), self.rejoin()).await {
                        Ok(Ok(None)) => {
                            last_status = Instant::now();
                            rejoins.push_back(last_status);
                            clock = PlaybackClock::new(self.status.position);
                            report(self.status);
                            continue;
                        }
                        Ok(Ok(Some(end))) => return Ok(end),
                        Ok(Err(e)) if e.is::<LoadRejected>() => return Err(e),
                        _ => return Err(error).context("Chromecast stopped responding. Check the TV before continuing on this device."),
                    }
                }
                Err(error) if error.is::<std::io::Error>() || error.is::<native_tls::Error>() => {
                    return Err(error)
                        .context("Chromecast stopped responding after repeated connection loss");
                }
                Err(error) => return Err(error),
            };
            let event = match event {
                Event::Message {
                    custom: true, data, ..
                } => {
                    let Some(link) = &mut self.link else {
                        continue;
                    };
                    if data["type"] == "BUFFER" && data["nonce"] == link.nonce {
                        if let Some(seconds) = data["seconds"]
                            .as_f64()
                            .filter(|n| (0.0..=180.).contains(n))
                        {
                            self.buffered = Some((Instant::now(), self.status.position + seconds));
                            self.status.ready_seconds =
                                Some(self.relay.job.as_ref().map_or(seconds, |job| {
                                    seconds.min(
                                        (job.ready_until - (self.status.position - self.offset))
                                            .max(0.),
                                    )
                                }));
                            report(self.status);
                        }
                        continue;
                    }
                    let Some(action) = link.action(&data, self.status.position) else {
                        continue;
                    };
                    Event::Command(Some(action))
                }
                other => other,
            };
            let target = match event {
                Event::Command(command) => {
                    match command {
                        Some(Command::Pause(paused)) => {
                            self.status.paused = paused;
                            clock = PlaybackClock::new(self.status.position);
                            self.media(json!({"type":if paused {"PAUSE"} else {"PLAY"}}))
                                .await?;
                            continue;
                        }
                        Some(Command::Seek(t)) => t,
                        Some(Command::Volume(v)) => {
                            self.media(json!({"type":"SET_VOLUME","volume":{"level":(v/100.).clamp(0.,1.)}})).await?;
                            continue;
                        }
                        Some(Command::Mute(v)) => {
                            self.media(json!({"type":"SET_VOLUME","volume":{"muted":v}}))
                                .await?;
                            continue;
                        }
                        Some(Command::Subtitle(track)) => {
                            self.pause_for_switch().await?;
                            report(self.status);
                            return Ok(SessionEnd::Subtitle(track));
                        }
                        Some(Command::Quality(quality)) => {
                            self.pause_for_switch().await?;
                            report(self.status);
                            return Ok(SessionEnd::Quality(quality));
                        }
                        Some(Command::Audio(track)) => {
                            self.pause_for_switch().await?;
                            report(self.status);
                            return Ok(SessionEnd::Audio(track));
                        }
                        Some(Command::Stop) | None => {
                            self.stop_receiver().await?;
                            return Ok(SessionEnd::Stopped);
                        }
                    }
                }
                Event::Tick => {
                    if let Some(job) = self.relay.job.as_mut() {
                        if let Err(error) = job.check() {
                            return Err(LoadRejected(None)).context(error.to_string());
                        }
                        if self.status.buffering || count.is_multiple_of(4) {
                            job.maintain(self.status.position - self.offset).await?;
                        }
                    }
                    // A receiver fetching a new scene may be silent for several
                    // polls. Only its reports can confirm a stalled playhead.
                    // Missing replies have a separate transport timeout above.
                    let frozen = clock.frozen_for(self.status, last_status);
                    if recovered_at.is_some_and(|at: f64| self.status.position >= at + 60.) {
                        recovered_at = None;
                    }
                    if frozen >= Duration::from_secs(8) && recovered_at.is_none() {
                        recovered_at = Some(self.status.position);
                        self.restart_confirmed(&mut report).await?;
                        last_status = Instant::now();
                        waiting = 0;
                        clock = PlaybackClock::new(self.status.position);
                        continue;
                    }
                    if frozen >= Duration::from_secs(12) {
                        let _ = self.stop_receiver().await;
                        // The bounded restart was already consumed. Do not
                        // let the owner mistake a second stall for a new
                        // codec rejection and launch yet another LOAD.
                        bail!(
                            "The TV stopped playing again after reconnecting. Your position is saved."
                        );
                    }
                    if !self.relay.is_server_backed()
                        && waiting < 15
                        && !self.status.paused
                        && !self.status.buffering
                        && (self.text_track.is_some()
                            || self
                                .relay
                                .job
                                .as_ref()
                                .is_some_and(|j| j.embedded.is_some()))
                        && !self.relay.captions_requested()
                    {
                        waiting += 1;
                        if waiting == 4
                            && let Some(id) = self.text_track
                        {
                            self.media(json!({"type":"EDIT_TRACKS_INFO","activeTrackIds":[id]}))
                                .await?;
                        }
                        if waiting == 15 {
                            report(Status {
                                subtitle_warning: true,
                                ..self.status
                            });
                        }
                    }
                    count += 1;
                    continue;
                }
                Event::Message { media, data, .. } => {
                    if !media {
                        continue;
                    }
                    if self.for_load(&data)
                        && matches!(data["type"].as_str(), Some("ERROR" | "LOAD_FAILED"))
                    {
                        return Err(LoadRejected::from_status(&data).into());
                    }
                    if data["type"] != "MEDIA_STATUS" {
                        continue;
                    }
                    let Some(state) = data["status"].as_array().and_then(|list| {
                        list.iter().find(|state| state["mediaSessionId"] == self.id)
                    }) else {
                        if data["status"][0]["playerState"] == "PLAYING" {
                            return Ok(SessionEnd::Stopped);
                        }
                        continue;
                    };
                    if state["media"]["contentId"]
                        .as_str()
                        .is_some_and(|url| url != self.relay.movie)
                    {
                        return Ok(SessionEnd::Stopped);
                    }
                    if state["playerState"] == "IDLE" {
                        let outcome = idle_end(state, self.status.position, self.duration);
                        if outcome.is_ok()
                            || !matches!(state["idleReason"].as_str(), Some("ERROR" | "FINISHED"))
                        {
                            return outcome;
                        }
                        // A TV can drop straight from BUFFERING to IDLE with
                        // currentTime=0. Keep the last confirmed picture.
                        if recovered_at.is_some_and(|at| self.status.position < at + 60.) {
                            bail!(
                                "The TV stopped playing again after reconnecting. Your position is saved."
                            );
                        }
                        recovered_at = Some(self.status.position);
                        self.restart_confirmed(&mut report).await?;
                        last_status = Instant::now();
                        waiting = 0;
                        clock = PlaybackClock::new(self.status.position);
                        continue;
                    }
                    last_status = Instant::now();
                    if state["playerState"] == "BUFFERING"
                        && let Some(time) = state["currentTime"].as_f64()
                        && let Some(target) =
                            self.relay.remote_seek(self.status.position, time).await
                    {
                        target
                    } else {
                        self.update(state);
                        report(self.status);
                        continue;
                    }
                }
            };
            let target = self.target(target);
            recovered_at = None;
            // Keep the user's choice across a format retry.
            report(Status {
                position: target,
                buffering: true,
                ready_seconds: None,
                ..self.status
            });
            timeout(Duration::from_secs(60), self.seek_video(target))
                .await
                .context("Chromecast seek timed out")??;
            last_status = Instant::now();
            waiting = 0;
            clock = PlaybackClock::new(self.status.position);
            report(self.status);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod receiver_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Subtitles;
    use reqwest::{Client, Method, StatusCode};
    use std::{fs, net::Ipv4Addr};

    #[test]
    fn receiver_can_reduce_automatic_quality_without_overriding_explicit_choices() {
        let media = Media {
            height: 1080,
            width: 1920,
            video: "h264".into(),
            ..Default::default()
        };
        let mut conversion = Conversion {
            movie: Movie {
                receiver: Default::default(),
                source: "local.mp4".into(),
                title: "test".into(),
                position: 720.,
                paused: false,
                subtitles: None,
            },
            plan: media.plan(None).unwrap(),
            media,
            vtt: None,
            _bridge: None,
        };
        let wifi = Capabilities {
            height: 1080,
            kbps: 9000,
        };
        let slow = Capabilities {
            height: 1080,
            kbps: 2900,
        };
        conversion.adapt(wifi).unwrap();
        assert_eq!(conversion.plan.height, None);
        conversion.media.copy_only = true;
        assert!(conversion.adapt(slow).unwrap_err().is::<LoadRejected>());
        conversion.media.copy_only = false;
        conversion.adapt(slow).unwrap();
        assert_eq!(conversion.plan.height, Some(720));
        assert!(conversion.media.extra_reserve);
        conversion.media.quality = crate::Quality::Hd;
        conversion.plan = conversion.media.plan(None).unwrap();
        conversion.adapt(slow).unwrap();
        assert_eq!(conversion.plan.height, Some(1080));
    }

    #[test]
    fn a_paused_first_picture_must_be_at_the_requested_scene() {
        assert!(!autoplay(false, 720.));
        assert!(!autoplay(true, 0.));
        assert!(!at_start(0., 720., false));
        assert!(!at_start(722., 720., true));
        assert!(at_start(719.75, 720., true));
        assert!(at_start(722., 720., false));
    }

    #[test]
    fn lost_handoff_requires_proof_that_the_tv_is_loading_our_movie() {
        let url = "http://192.168.1.3:8000/unique/video";
        let state = json!({"mediaSessionId":5, "media":{"contentId":url}});
        assert_eq!(rejoin_id(&state, 0, url), Some(5));
        assert_eq!(rejoin_id(&state, 0, "another"), None);
        assert_eq!(rejoin_id(&state, 5, "another"), None);
        assert_eq!(rejoin_id(&state, 6, url), None);
        let short = json!({"mediaSessionId":5});
        assert_eq!(rejoin_id(&short, 0, url), None);
        assert_eq!(rejoin_id(&short, 5, url), Some(5));
    }

    #[test]
    fn load_ignores_initial_idle_and_previous_sessions_but_catches_late_rejection() {
        let url = "http://example.test/stream";
        let initial = json!({"requestId":5,"status":[{"playerState":"IDLE","mediaSessionId":1}]});
        assert!(matching_load(&initial, 5, 0, url).unwrap().is_none());
        let buffering =
            json!({"requestId":5,"status":[{"playerState":"BUFFERING","mediaSessionId":2}]});
        assert_eq!(
            matching_load(&buffering, 5, 0, url).unwrap().unwrap()["mediaSessionId"],
            2
        );
        let stale = json!({"requestId":0,"status":[{"playerState":"IDLE","mediaSessionId":1,"idleReason":"INTERRUPTED"}]});
        assert!(matching_load(&stale, 5, 2, url).unwrap().is_none());
        let late = json!({"requestId":0,"status":[{"mediaSessionId":2,"playerState":"IDLE","idleReason":"ERROR","detailedErrorCode":316,"error":"secret"}]});
        let err = matching_load(&late, 5, 2, url).unwrap_err();
        assert!(err.is::<LoadRejected>() && err.to_string().contains("316"));
        assert!(!err.to_string().contains("secret"));
        let playing = json!({"requestId":7,"status":[{"mediaSessionId":2,"playerState":"PLAYING","currentTime":0.5}]});
        assert!(matching_load(&playing, 5, 2, url).unwrap().is_some());
    }

    #[test]
    fn only_automatic_stalls_reduce_quality() {
        use crate::Quality::*;
        assert!(reduce_on_stall(Auto, Some(1080), false, 0.));
        assert!(reduce_on_stall(Auto, None, true, 6.));
        assert!(!reduce_on_stall(Auto, None, true, 0.));
        assert!(!reduce_on_stall(Auto, Some(720), false, 0.));
        assert!(!reduce_on_stall(Hd, Some(1080), false, 0.));
        assert!(!reduce_on_stall(Original, None, true, 6.));
    }

    #[test]
    fn receiver_clock_detects_stalls_without_interrupting_a_pause() {
        let mut clock = PlaybackClock::new(60.);
        let at = |seconds| Instant::now() + Duration::from_secs(seconds);
        let mut state = Status {
            position: 60.,
            paused: true,
            ..Default::default()
        };
        assert!(clock.frozen_for(state, at(120)).is_zero());
        state.paused = false;
        state.buffering = true;
        assert!(clock.frozen_for(state, at(127)) < Duration::from_secs(8));
        assert!(clock.frozen_for(state, at(129)) >= Duration::from_secs(8));
        state.buffering = false;
        state.position = 62.;
        assert!(clock.frozen_for(state, at(130)).is_zero());
        assert!(clock.frozen_for(state, at(144)) > Duration::from_secs(12));
    }

    #[test]
    fn only_a_finished_receiver_can_advance_the_queue() {
        for reason in ["CANCELLED", "INTERRUPTED", "UNKNOWN"] {
            assert_eq!(
                idle_end(&json!({"idleReason": reason}), 60., Some(3600.)).unwrap(),
                SessionEnd::Stopped
            );
        }
        assert!(
            idle_end(&json!({"idleReason":"ERROR"}), 60., None)
                .unwrap_err()
                .is::<LoadRejected>()
        );
        assert!(
            idle_end(&json!({"idleReason":"FINISHED"}), 60., Some(3600.))
                .unwrap_err()
                .is::<LoadRejected>()
        );
        assert!(
            !idle_end(&json!({}), 60., Some(3600.))
                .unwrap_err()
                .is::<LoadRejected>()
        );
        assert_eq!(
            idle_end(&json!({"idleReason":"FINISHED"}), 3598., Some(3600.)).unwrap(),
            SessionEnd::Finished
        );
    }

    #[tokio::test]
    async fn resume_decodes_the_scene_at_twelve_minutes_with_the_current_cue() {
        check_resume_scene(12, crate::Quality::Auto, false).await;
    }

    #[tokio::test]
    async fn paused_resume_at_twenty_nine_minutes_preserves_scene_and_text() {
        for quality in [crate::Quality::Auto, crate::Quality::Mobile] {
            check_resume_scene(29, quality, true).await;
        }
    }

    // Only the requested scene is white. Decode the bytes at the Cast LOAD
    // timestamp, including long-GOP copy and a fresh 720p encode.
    async fn check_resume_scene(minutes: u32, quality: crate::Quality, paused: bool) {
        let position = f64::from(minutes * 60);
        let duration = position + 6.;
        let dir = tempfile::tempdir().unwrap();
        let ip = Ipv4Addr::LOCALHOST.into();
        let video = dir.path().join("episode.mkv");
        fs::write(
            dir.path().join("sv.srt"),
            format!(
                "1\n00:{:02}:58,000 --> 00:{minutes:02}:02,000\nHej!\n\n",
                minutes - 1
            ),
        )
        .unwrap();
        let ffmpeg = kinora_media::tool_path("ffmpeg");
        let status = tokio::process::Command::new(&ffmpeg)
            .current_dir(dir.path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=black:size=128x72:rate=12:duration={duration}"),
                "-i",
                "sv.srt",
                "-map",
                "0:v",
                "-map",
                "1:s",
                "-vf",
                &format!(
                    "drawbox=color=white:t=fill:enable='between(t,{},{})'",
                    position - 0.5,
                    position + 0.5
                ),
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-threads",
                "2",
                "-g",
                "101",
                "-sc_threshold",
                "0",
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
            duration: Some(duration),
            quality,
            cache: dir.path().to_owned(),
            ..Default::default()
        };
        let c = Conversion {
            plan: media.plan(None).unwrap(),
            media,
            movie: Movie {
                receiver: Default::default(),
                source: source.movie.clone(),
                title: "Episode".into(),
                position,
                paused,
                subtitles: Some(Subtitles {
                    source: source.movie.clone(),
                    index: Some(1),
                    language: "sv".into(),
                    delay: 0.,
                }),
            },
            vtt: None,
            _bridge: Some(source),
        };
        let job = c.prepare(position).await.unwrap();
        let start = job.start;
        if quality == crate::Quality::Auto {
            assert!(job.copy && job.fmp4 && start > 0.75);
        } else {
            assert!(!job.copy);
        }
        let mp4 = job.fmp4;
        assert!((job.offset + start - position).abs() < 0.1);
        let relay = c.relay(ip, ip, job).await.unwrap();
        let msg = load(&c.movie, &relay, HLS);
        assert_eq!(msg["autoplay"], false);
        assert_eq!(msg["currentTime"], start);
        assert_eq!(msg["media"]["streamType"], "BUFFERED");
        let client = Client::builder().no_proxy().build().unwrap();
        let url = reqwest::Url::parse(&relay.movie).unwrap();
        let get = |path: &str| {
            let req = client.get(url.join(path).unwrap());
            async move {
                req.send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap()
                    .bytes()
                    .await
                    .unwrap()
            }
        };
        for name in ["index.m3u8", "index_vtt.m3u8"] {
            let body = get(name).await;
            let playlist = std::str::from_utf8(&body).unwrap();
            assert!(playlist.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
            assert!(playlist.ends_with("#EXT-X-ENDLIST\n"));
            assert_eq!(body, get(name).await);
        }
        let bytes = if mp4 {
            let mut bytes = get("init.mp4").await.to_vec();
            bytes.extend_from_slice(&get("part000000.m4s").await);
            bytes
        } else {
            get("part000000.ts").await.to_vec()
        };
        let first = dir.path().join(if mp4 { "first.mp4" } else { "first.ts" });
        fs::write(&first, bytes).unwrap();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(first)
            .args([
                "-ss",
                &start.to_string(),
                "-frames:v",
                "1",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .await
            .unwrap();
        assert!(decoded.status.success());
        assert!(!decoded.stdout.is_empty());
        assert!(decoded.stdout.iter().all(|&pixel| pixel > 180));
        assert!(String::from_utf8_lossy(&get("part000000.vtt").await).contains("Hej!"));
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
        let mut c = Conversion {
            plan: media.plan(None).unwrap(),
            media,
            movie: Movie {
                receiver: Default::default(),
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
        for quality in [crate::Quality::Auto, crate::Quality::Mobile] {
            c.media.quality = quality;
            c.plan = c.media.plan(None).unwrap();
            let job = timeout(Duration::from_secs(12), c.prepare(4.))
                .await
                .unwrap()
                .unwrap();
            let relay = c.relay(ip, ip, job).await.unwrap();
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
            let list = get("index.m3u8").await;
            let vtt = get("index_vtt.m3u8").await;
            assert!(vtt.contains("part000000.vtt") && !vtt.contains("#EXT-X-MAP"));
            assert!(!relay.video_requested());
            let msg = load(&c.movie, &relay, HLS);
            if c.plan.fmp4 {
                assert_eq!(msg["media"]["hlsVideoSegmentFormat"], "fmp4");
                assert_eq!(msg["media"]["hlsSegmentFormat"], "fmp4");
                assert!(list.contains("init.mp4") && list.contains("part000000.m4s"));
                let init = client
                    .get(url.join("init.mp4").unwrap())
                    .send()
                    .await
                    .unwrap();
                assert_eq!(init.headers()["content-type"], "video/mp4");
                let mut file = init.bytes().await.unwrap().to_vec();
                let part = client
                    .get(url.join("part000000.m4s").unwrap())
                    .send()
                    .await
                    .unwrap();
                assert_eq!(part.headers()["access-control-allow-origin"], "*");
                file.extend_from_slice(&part.bytes().await.unwrap());
                let check = dir.path().join("fragment.mp4");
                fs::write(&check, file).unwrap();
                let decoded = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"))
                    .args(["-v", "error", "-xerror", "-i"])
                    .arg(check)
                    .args(["-f", "null", "-"])
                    .status()
                    .await
                    .unwrap();
                assert!(decoded.success() && relay.video_requested());
            } else {
                assert!(list.contains("part000000.ts"));
            }
            let cue = get("part000000.vtt").await;
            assert!(
                cue.contains(if c.plan.fmp4 {
                    "00:00:01.350 --> 00:00:02.550"
                } else {
                    "MPEGTS:22500"
                }) && cue.contains("Hej")
                    && !cue.contains("Hello"),
                "{cue}"
            );
            assert!(
                !load(&c.movie, &relay, HLS)
                    .to_string()
                    .contains("trackContentId")
            );
        }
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
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=880:sample_rate=48000:duration=7",
                    "-map",
                    "0:v",
                    "-map",
                    "1:a",
                    "-map",
                    "2:a",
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
                audio_index: Some(2),
                alternate_audio: true,
                audio_delay: 0.35,
                cache: dir.path().to_owned(),
                ..Default::default()
            };
            let c = Conversion {
                plan: media.plan(None).unwrap(),
                media,
                movie: Movie {
                    receiver: Default::default(),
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
            let relay = c.relay(ip, ip, job).await.unwrap();
            let msg = load(&c.movie, &relay, HLS);
            assert_eq!(msg["currentTime"], 0.5);
            assert_eq!(msg["media"]["hlsVideoSegmentFormat"], "mpeg2_ts");
            assert_eq!(msg["media"]["hlsSegmentFormat"], "ts");
            assert!(!msg.to_string().contains(&c.movie.source));
            let list = client.get(&relay.movie).send().await.unwrap();
            assert_eq!(list.headers()["content-type"], HLS);
            let text = list.text().await.unwrap();
            assert!(text.starts_with("#EXTM3U") && text.contains("index.m3u8"));
            assert!(
                text.contains("CODECS=\"avc1.") && text.contains(",mp4a.40.2"),
                "{text}"
            );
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
                .arg(&file)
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
            // The default soundtrack is silence. The selected track must
            // contain the tone, delayed by 350 ms even after the initial seek.
            let decoded = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"))
                .args(["-v", "error", "-i"])
                .arg(&file)
                .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1"])
                .output()
                .await
                .unwrap();
            assert!(decoded.status.success());
            let first = decoded
                .stdout
                .as_chunks::<2>()
                .0
                .iter()
                .position(|b| i16::from_le_bytes(*b) > 500)
                .expect("missing alternate audio");
            let onset = first as f64 / 48000.;
            assert!((0.31..0.42).contains(&onset), "{codec} onset {onset}");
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
            receiver: Default::default(),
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
