//! Exercise the real Cast V2 control channel, TLS and LAN HTTP relay
//! on an ephemeral loopback port.
mod custom;
mod startup;
use super::*;
use std::net::Ipv4Addr;
use tokio::net::TcpListener;
use tokio_native_tls::TlsAcceptor;

const TRANSPORT: &str = "test-receiver";

struct Receiver {
    channel: Channel,
    movie: String,
    id: u64,
    time: f64,
    state: &'static str,
}

impl Receiver {
    async fn accept(listener: &TcpListener, tls: &TlsAcceptor) -> Result<Self> {
        let (tcp, _) = listener.accept().await?;
        Ok(Self {
            channel: Channel {
                socket: tls.accept(tcp).await?,
                buffer: Vec::new(),
                request: 0,
            },
            movie: String::new(),
            id: 1,
            time: 0.,
            state: "PAUSED",
        })
    }

    async fn send(&mut self, namespace: &str, data: Value) -> Result<()> {
        let source = if matches!(namespace, MEDIA | NAMESPACE) {
            TRANSPORT
        } else {
            RECEIVER
        };
        let frame = Frame {
            source: source.into(),
            destination: "sender-0".into(),
            namespace: namespace.into(),
            payload: Some(data.to_string()),
            ..Default::default()
        }
        .encode_to_vec();
        let socket = &mut self.channel.socket;
        socket.write_u32(frame.len() as u32).await?;
        socket.write_all(&frame).await?;
        socket.flush().await?;
        Ok(())
    }

    async fn media_request(&mut self) -> Result<Value> {
        loop {
            let frame = self.channel.read().await?;
            let data: Value = serde_json::from_str(frame.payload.as_deref().unwrap())?;
            match frame.namespace.as_str() {
                CONTROL => {
                    let app = json!({"appId":APP, "transportId":TRANSPORT});
                    let status = json!({
                        "type":"RECEIVER_STATUS", "status":{"applications":[app]}
                    });
                    self.send(CONTROL, status).await?;
                }
                HEARTBEAT => self.send(HEARTBEAT, json!({"type":"PONG"})).await?,
                CONNECTION => {}
                MEDIA => return Ok(data),
                _ => bail!("Unexpected namespace"),
            }
        }
    }

    async fn status(&mut self, request: &Value) -> Result<()> {
        let state = json!({
            "mediaSessionId": self.id, "playerState": self.state,
            "currentTime": self.time, "media": {"contentId": self.movie}
        });
        let data = json!({"type":"MEDIA_STATUS","requestId":request,"status":[state]});
        self.send(MEDIA, data).await
    }

    async fn load(&mut self, data: &Value, target: f64) -> Result<()> {
        assert_eq!(data["type"], "LOAD");
        assert_eq!(data["autoplay"], false);
        assert_eq!(data["currentTime"], target);
        let url = data["media"]["contentId"].as_str().unwrap();
        assert_ne!(url, self.movie);
        self.movie = url.to_owned();
        let bytes = reqwest::Client::builder()
            .no_proxy()
            .build()?
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        assert_eq!(&bytes[..], b"movie");
        Ok(())
    }
}

async fn television(listener: TcpListener, tls: TlsAcceptor) -> Result<()> {
    // Drop the socket after the first video GET but before the LOAD
    // acknowledgement. The next connection must join this same item.
    let mut first = Receiver::accept(&listener, &tls).await?;
    let request = first.media_request().await?;
    first.load(&request, 720.).await?;
    let movie = first.movie.clone();
    first.channel.socket.shutdown().await?;
    drop(first);
    let mut tv = Receiver::accept(&listener, &tls).await?;
    tv.movie = movie;
    let mut corrected = false;
    let mut jumped = false;
    loop {
        let data = tv.media_request().await?;
        let request = &data["requestId"];
        match data["type"].as_str().unwrap() {
            "GET_STATUS" => tv.status(request).await?,
            "SEEK" if !corrected => {
                // Simulate firmware that initially ignores LOAD.currentTime.
                assert_eq!(data["currentTime"], 720.);
                assert_eq!(data["resumeState"], "PLAYBACK_PAUSE");
                corrected = true;
                tv.time = 720.;
                tv.status(request).await?;
            }
            "PLAY" => {
                assert!(corrected);
                assert_eq!(tv.state, "PAUSED");
                tv.state = "PLAYING";
                tv.status(request).await?;
                tv.time += 0.25;
                tv.status(&json!(0)).await?;
            }
            "SEEK" => {
                assert!(!jumped);
                jumped = true;
                assert_eq!(data["currentTime"], 812.5);
                tv.time = 812.5;
                tv.status(request).await?;
                // While stuck, the TV reports a bogus zero timestamp.
                tv.state = "BUFFERING";
                tv.time = 0.;
                tv.status(&json!(0)).await?;
            }
            "LOAD" => {
                assert!(jumped);
                assert_eq!(tv.id, 1);
                tv.load(&data, 812.5).await?;
                tv.id = 2;
                tv.state = "PAUSED";
                tv.time = 812.5;
                tv.status(request).await?;
            }
            "STOP" => {
                assert_eq!(data["mediaSessionId"], 2);
                tokio::time::sleep(Duration::from_millis(25)).await;
                tv.state = "IDLE";
                return tv.status(request).await;
            }
            _ => bail!("Unexpected Cast request"),
        }
    }
}

async fn test_tls() -> Result<TlsAcceptor> {
    let dir = tempfile::tempdir()?;
    let cert = dir.path().join("cert.pem");
    let key = dir.path().join("key.pem");
    let output = tokio::process::Command::new("openssl")
        .args([
            "req", "-x509", "-nodes", "-newkey", "rsa:2048", "-days", "1",
        ])
        .args(["-subj", "/CN=localhost", "-keyout"])
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .output()
        .await?;
    ensure!(output.status.success(), "Cannot generate test certificate");
    let cert = std::fs::read(cert)?;
    let key = std::fs::read(key)?;
    let identity = native_tls::Identity::from_pkcs8(&cert, &key)?;
    Ok(TlsAcceptor::from(native_tls::TlsAcceptor::new(identity)?))
}

#[tokio::test]
async fn lost_ack_one_absolute_seek_and_buffering_at_zero() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let file = dir.path().join("movie.mp4");
    std::fs::write(&file, b"movie")?;
    let movie = Movie {
        receiver: Default::default(),
        source: file.display().to_string(),
        title: "Test".into(),
        paused: false,
        position: 720.,
        subtitles: None,
    };
    let sender = async {
        let mut session = Session::start(
            address,
            &movie,
            "video/mp4",
            None,
            None,
            Some(3600.),
            |_| {},
        )
        .await?;
        assert_eq!(session.status.position, 720.25);
        session.seek_video(812.5).await?;
        let (tx, mut rx) = mpsc::channel(1);
        let mut recoveries = 0;
        let end = session
            .run(&mut rx, |s| {
                assert!(s.position >= 812.5);
                if s.recovering {
                    recoveries += 1;
                }
                if s.position >= 812.75 && !s.buffering {
                    let _ = tx.try_send(Command::Stop);
                }
            })
            .await?;
        assert_eq!(end, SessionEnd::Stopped);
        assert_eq!(recoveries, 1);
        Ok::<(), anyhow::Error>(())
    };
    timeout(Duration::from_secs(30), async {
        tokio::try_join!(sender, television(listener, tls))
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn repeated_outages_survive_a_failed_reconnect() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("movie.mp4");
    std::fs::write(&file, b"movie")?;
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: file.display().to_string(),
        title: "Test".into(),
        paused: false,
        position: 720.,
        subtitles: None,
    };
    let sender = async {
        let session = Session::start(
            address,
            &movie,
            "video/mp4",
            None,
            None,
            Some(3600.),
            |_| {},
        )
        .await?;
        let (tx, mut rx) = mpsc::channel(1);
        let mut rejoined = false;
        let end = session
            .run(&mut rx, |s| {
                assert!(s.position >= 720.);
                if s.position >= 723. {
                    rejoined = true;
                    let _ = tx.try_send(Command::Stop);
                }
            })
            .await?;
        ensure!(rejoined && end == SessionEnd::Stopped);
        Ok::<(), anyhow::Error>(())
    };
    let receiver = async {
        let mut tv = Receiver::accept(&listener, &tls).await?;
        let load = tv.media_request().await?;
        tv.load(&load, 720.).await?;
        tv.time = 720.;
        tv.status(&load["requestId"]).await?;
        let play = tv.media_request().await?;
        ensure!(play["type"] == "PLAY");
        tv.state = "PLAYING";
        tv.status(&play["requestId"]).await?;
        tv.time += 0.25;
        tv.status(&json!(0)).await?;
        ensure!(tv.media_request().await?["type"] == "GET_STATUS");
        let url = tv.movie.clone();
        tv.channel.socket.shutdown().await?;
        drop(tv);

        // The network is still down when the sender first reconnects.
        let mut failed = Receiver::accept(&listener, &tls).await?;
        ensure!(failed.media_request().await?["type"] == "GET_STATUS");
        failed.channel.socket.shutdown().await?;
        drop(failed);

        // A second interruption within the same minute used to end
        // playback. Refuse connections for five real seconds here.
        let outage = Instant::now();
        while outage.elapsed() < Duration::from_secs(5) {
            let Ok(accepted) = timeout(
                Duration::from_secs(5).saturating_sub(outage.elapsed()),
                listener.accept(),
            )
            .await
            else {
                break;
            };
            drop(accepted?);
        }
        for time in [721., 723.] {
            let mut tv = Receiver::accept(&listener, &tls).await?;
            let poll = tv.media_request().await?;
            ensure!(poll["type"] == "GET_STATUS");
            tv.movie = url.clone();
            tv.state = "PLAYING";
            tv.time = time;
            tv.status(&poll["requestId"]).await?;
            if time == 721. {
                ensure!(outage.elapsed() < Duration::from_secs(15));
                ensure!(tv.media_request().await?["type"] == "GET_STATUS");
                tv.channel.socket.shutdown().await?;
            } else {
                ensure!(tv.media_request().await?["type"] == "STOP");
            }
        }
        Ok::<(), anyhow::Error>(())
    };
    timeout(Duration::from_secs(15), async {
        tokio::try_join!(sender, receiver)
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn paired_server_load_keeps_absolute_time_and_text_without_a_phone_relay() -> Result<()> {
    for position in [0., 720., 1740.] {
        for paused in [true, false] {
            timeout(Duration::from_secs(8), server_scene(position, paused)).await??;
        }
    }
    Ok(())
}

async fn server_scene(position: f64, paused: bool) -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: "http://192.168.10.2:7000/api/cast/grant/master.m3u8".into(),
        title: "Example".into(),
        position,
        paused,
        subtitles: Some(crate::Subtitles {
            source: "private".into(),
            index: Some(2),
            language: "sv".into(),
            delay: 0.,
        }),
    };
    let sender = Session::start(address, &movie, HLS, None, None, Some(3600.), |_| {});
    let receiver = async {
        let mut tv = Receiver::accept(&listener, &tls).await?;
        let load = tv.media_request().await?;
        assert_eq!(load["media"]["contentId"], movie.source);
        assert_eq!(
            load["media"]["tracks"][0]["trackContentId"],
            "http://192.168.10.2:7000/api/cast/grant/captions.vtt"
        );
        assert_eq!(load["media"]["tracks"][0]["language"], "sv");
        assert!(!load.to_string().contains("private"));
        assert_eq!(load["currentTime"], position);
        if paused || position > 0. {
            assert_eq!(load["autoplay"], false);
        }
        tv.movie = movie.source.clone();
        tv.time = position;
        if load["autoplay"] == true {
            tv.state = "PLAYING";
        }
        tv.status(&load["requestId"]).await?;
        if !paused {
            while tv.state == "PAUSED" {
                let cmd = tv.media_request().await?;
                if cmd["type"] == "PLAY" {
                    tv.state = "PLAYING";
                }
                tv.status(&cmd["requestId"]).await?;
            }
            tv.time += 0.25;
            tv.status(&json!(0)).await?;
        }
        Ok::<_, anyhow::Error>(tv)
    };
    let (session, _) = tokio::try_join!(sender, receiver)?;
    assert!(session.relay.is_server_backed());
    assert_eq!(session.status.paused, paused);
    assert_eq!(
        session.status.position,
        if paused { position } else { position + 0.25 }
    );
    Ok(())
}

#[tokio::test]
async fn delayed_status_during_buffering_does_not_reload_the_old_scene() -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: "http://192.168.10.2:7000/api/cast/grant/master.m3u8".into(),
        title: "Test".into(),
        position: 720.,
        paused: false,
        subtitles: None,
    };
    let sender = async {
        let session = Session::start(address, &movie, HLS, None, None, Some(3600.), |_| {}).await?;
        let (tx, mut rx) = mpsc::channel(1);
        let mut arrived = false;
        let end = session
            .run(&mut rx, |s| {
                assert!(!s.recovering, "reloaded from a stale buffering report");
                if !s.buffering && s.position == 1740. {
                    arrived = true;
                    let _ = tx.try_send(Command::Stop);
                }
            })
            .await?;
        ensure!(arrived && end == SessionEnd::Stopped);
        Ok::<(), anyhow::Error>(())
    };
    let receiver = async {
        let mut tv = Receiver::accept(&listener, &tls).await?;
        let load = tv.media_request().await?;
        assert_eq!(load["currentTime"], 720.);
        tv.movie = movie.source.clone();
        tv.time = 720.;
        tv.status(&load["requestId"]).await?;
        while tv.state == "PAUSED" {
            let cmd = tv.media_request().await?;
            if cmd["type"] == "PLAY" {
                tv.state = "PLAYING";
            }
            tv.status(&cmd["requestId"]).await?;
        }
        tv.time += 0.25;
        tv.status(&json!(0)).await?;
        // After a five-second interruption the receiver starts fetching
        // the new scene. Its next reply arrives after the stall threshold,
        // but the control connection was only quiet for four seconds.
        let start = Instant::now();
        tv.state = "BUFFERING";
        tv.time = 0.;
        loop {
            let cmd = tv.media_request().await?;
            if cmd["type"] == "STOP" {
                assert_eq!(tv.time, 1740.);
                tv.state = "IDLE";
                return tv.status(&cmd["requestId"]).await;
            }
            assert_eq!(cmd["type"], "GET_STATUS");
            if tv.state == "BUFFERING" && start.elapsed() >= Duration::from_secs(5) {
                tokio::time::sleep(Duration::from_secs(4)).await;
                tv.state = "PLAYING";
                tv.time = 1740.;
            }
            tv.status(&cmd["requestId"]).await?;
        }
    };
    timeout(Duration::from_secs(20), async {
        tokio::try_join!(sender, receiver)
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn stream_server_uses_receiver_text_id_after_resume() -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: "http://192.168.10.2:7000/api/cast/grant/master.m3u8".into(),
        title: "Example".into(),
        position: 1740.,
        paused: false,
        subtitles: None,
    };
    let sender = Session::start(address, &movie, HLS, None, None, Some(3600.), |_| {});
    let receiver = async {
        let mut tv = Receiver::accept(&listener, &tls).await?;
        let load = tv.media_request().await?;
        assert_eq!(load["media"]["contentId"], movie.source);
        assert!(load["media"]["tracks"].is_null());
        assert_eq!(load["currentTime"], 1740.);
        tv.movie = movie.source.clone();
        tv.time = 1740.;
        tv.send(MEDIA,json!({"type":"MEDIA_STATUS","requestId":load["requestId"],"status":[{
            "mediaSessionId":tv.id,"playerState":"PAUSED","currentTime":tv.time,
            "media":{"contentId":tv.movie,"tracks":[{"type":"AUDIO","trackId":1},{"type":"TEXT","trackId":7}]}
        }]})).await?;
        let mut selected = false;
        while tv.state == "PAUSED" {
            let cmd = tv.media_request().await?;
            match cmd["type"].as_str() {
                Some("EDIT_TRACKS_INFO") => {
                    assert_eq!(cmd["activeTrackIds"], json!([7]));
                    selected = true;
                }
                Some("PLAY") => tv.state = "PLAYING",
                _ => {}
            }
            tv.status(&cmd["requestId"]).await?;
        }
        assert!(selected);
        tv.time += 0.25;
        tv.status(&json!(0)).await?;
        Ok::<_, anyhow::Error>(tv)
    };
    let (session, _) = timeout(Duration::from_secs(12), async {
        tokio::try_join!(sender, receiver)
    })
    .await??;
    assert!(session.relay.is_server_backed());
    Ok(())
}

// An accelerated episode on the real TLS control channel. The independent
// clock tests decode video and cues. A control outage must not issue LOAD.
#[tokio::test]
async fn episode_rejoins_at_one_and_forty_two_minutes_without_reloading() -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: "http://192.168.10.2:7000/api/cast/grant/master.m3u8".into(),
        title: "Test".into(),
        paused: false,
        position: 0.,
        subtitles: None,
    };
    let sender = async {
        let session = Session::start(address, &movie, HLS, None, None, Some(3600.), |_| {}).await?;
        let (tx, mut rx) = mpsc::channel(1);
        let mut reconnects = 0;
        let mut last = 0.;
        let mut changing = false;
        let end = session
            .run(&mut rx, |s| {
                assert!(s.position >= last, "a reconnect reset the clock");
                last = s.position;
                if s.reconnecting {
                    reconnects += 1;
                    assert!(s.recovering);
                }
                if s.position >= 3599. && !changing {
                    changing = true;
                    tx.try_send(Command::Quality(crate::Quality::Mobile))
                        .unwrap();
                }
            })
            .await?;
        assert_eq!(end, SessionEnd::Quality(crate::Quality::Mobile));
        assert_eq!(reconnects, 2);
        assert_eq!(last, 3599.);
        Ok::<(), anyhow::Error>(())
    };
    let receiver = async {
        let mut tv = Receiver::accept(&listener, &tls).await?;
        let load = tv.media_request().await?;
        assert_eq!(load["type"], "LOAD");
        tv.movie = movie.source.clone();
        tv.state = "PLAYING";
        tv.status(&load["requestId"]).await?;
        for second in 1..=3599 {
            tv.time = f64::from(second);
            tv.status(&json!(0)).await?;
            if matches!(second, 60 | 2528) {
                // Wait for a poll after all previous frames, then sever TLS.
                let request = tv.media_request().await?;
                assert_eq!(request["type"], "GET_STATUS");
                tv.channel.socket.shutdown().await?;
                drop(tv);
                tv = Receiver::accept(&listener, &tls).await?;
                let probe = tv.media_request().await?;
                assert_eq!(probe["type"], "GET_STATUS");
                tv.movie = movie.source.clone();
                tv.state = "BUFFERING";
                tv.status(&probe["requestId"]).await?;
                tv.state = "PLAYING";
            }
        }
        loop {
            let cmd = tv.media_request().await?;
            match cmd["type"].as_str() {
                Some("GET_STATUS") => {}
                Some("PAUSE") => tv.state = "PAUSED",
                _ => bail!("unexpected control command {}", cmd["type"]),
            }
            tv.status(&cmd["requestId"]).await?;
            if tv.state == "PAUSED" {
                break;
            }
        }
        Ok::<(), anyhow::Error>(())
    };
    timeout(Duration::from_secs(20), async {
        tokio::try_join!(sender, receiver)
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn idle_error_reloads_once_at_confirmed_scene_with_captions_and_pause() -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: "http://192.168.10.2:7000/api/cast/grant/master.m3u8".into(),
        title: "Test".into(),
        paused: true,
        position: 720.,
        subtitles: Some(crate::Subtitles {
            source: "private".into(),
            index: Some(2),
            language: "sv".into(),
            delay: 0.,
        }),
    };
    let sender = async {
        let session = Session::start(address, &movie, HLS, None, None, Some(3600.), |_| {}).await?;
        let (_tx, mut rx) = mpsc::channel(1);
        let mut restarts = 0;
        let error = session
            .run(&mut rx, |s| {
                assert!(s.paused && s.position >= 720.);
                if s.recovering {
                    assert!(!s.reconnecting);
                    restarts += 1;
                }
            })
            .await
            .unwrap_err();
        assert_eq!(restarts, 1);
        assert!(!error.is::<LoadRejected>());
        ensure!(error.to_string().contains("again"));
        Ok::<(), anyhow::Error>(())
    };
    let receiver = async {
        let mut tv = Receiver::accept(&listener, &tls).await?;
        for (i, start) in [720., 1740.].into_iter().enumerate() {
            let load = loop {
                let cmd = tv.media_request().await?;
                match cmd["type"].as_str() {
                    Some("LOAD") => break cmd,
                    Some("GET_STATUS" | "EDIT_TRACKS_INFO") => (),
                    _ => bail!("Unexpected command {}", cmd["type"]),
                }
            };
            assert_eq!(load["autoplay"], false);
            assert_eq!(load["currentTime"], start);
            assert_eq!(load["media"]["tracks"][0]["language"], "sv");
            tv.movie = load["media"]["contentId"].as_str().unwrap().to_owned();
            tv.id = i as u64 + 1;
            tv.time = start;
            tv.status(&load["requestId"]).await?;
            tv.time = 1740.;
            tv.status(&json!(0)).await?;
            tv.state = "BUFFERING";
            tv.time = 0.;
            tv.status(&json!(0)).await?;
            tv.send(
                MEDIA,
                json!({"type":"MEDIA_STATUS","status":[{
                    "mediaSessionId":tv.id,"playerState":"IDLE","currentTime":0,
                    "idleReason":"ERROR","media":{"contentId":tv.movie}
                }]}),
            )
            .await?;
            tv.state = "PAUSED";
        }
        Ok::<_, anyhow::Error>(tv)
    };
    timeout(Duration::from_secs(12), async {
        tokio::try_join!(sender, receiver)
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn switch_after_lost_pause_reply_requires_same_paused_video() -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let movie = Movie {
        receiver: Default::default(),
        source: "http://192.168.10.2:7000/api/cast/grant/master.m3u8".into(),
        title: "Test".into(),
        position: 720.,
        paused: true,
        subtitles: None,
    };
    for (same, paused) in [(true, true), (true, false), (false, true)] {
        let sender = async {
            let mut session =
                Session::start(address, &movie, HLS, None, None, Some(3600.), |_| {}).await?;
            let result = session.pause_for_switch().await;
            if same && paused {
                result?;
                assert_eq!(session.status.position, 720.);
                assert!(session.status.paused);
            } else {
                assert!(!result.unwrap_err().is::<LoadRejected>());
            }
            Ok::<(), anyhow::Error>(())
        };
        let receiver = async {
            let mut tv = Receiver::accept(&listener, &tls).await?;
            let load = tv.media_request().await?;
            assert_eq!(load["type"], "LOAD");
            tv.movie = movie.source.clone();
            tv.time = movie.position;
            tv.status(&load["requestId"]).await?;
            assert_eq!(tv.media_request().await?["type"], "PAUSE");
            tv.channel.socket.shutdown().await?;
            drop(tv);
            let mut tv = Receiver::accept(&listener, &tls).await?;
            let probe = tv.media_request().await?;
            assert_eq!(probe["type"], "GET_STATUS");
            tv.movie = if same {
                movie.source.clone()
            } else {
                "another movie".into()
            };
            tv.state = if paused { "PAUSED" } else { "PLAYING" };
            tv.time = movie.position;
            tv.status(&probe["requestId"]).await
        };
        timeout(Duration::from_secs(12), async {
            tokio::try_join!(sender, receiver)
        })
        .await??;
    }
    Ok(())
}
