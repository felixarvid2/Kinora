//! Check the Kinora namespace over the same TLS channel as production LOAD.
use super::*;

const ART: &str = "https://images.metahub.space/poster/medium/tt1234567/img.jpg";
const VTT: &[u8] = b"WEBVTT\n\n00:12:00.000 --> 00:12:04.000\nTest\n";

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Unsupported,
    Rejected,
    Remote,
    Rejoin,
    Replaced,
}

impl Receiver {
    async fn handshake(&mut self, version: u8, rejoin: bool) -> Result<String> {
        loop {
            let frame = self.channel.read().await?;
            let data: Value = serde_json::from_str(frame.payload.as_deref().unwrap())?;
            match frame.namespace.as_str() {
                CONTROL => {
                    let apps = if rejoin || data["type"] == "LAUNCH" {
                        if !rejoin {
                            assert_eq!(data["appId"], "1234ABCD");
                        }
                        json!([{"appId":"1234ABCD","transportId":TRANSPORT}])
                    } else {
                        json!([])
                    };
                    self.send(
                        CONTROL,
                        json!({"type":"RECEIVER_STATUS","status":{"applications":apps}}),
                    )
                    .await?;
                }
                CONNECTION => {}
                HEARTBEAT => self.send(HEARTBEAT, json!({"type":"PONG"})).await?,
                MEDIA if rejoin => {
                    assert_eq!(data["type"], "GET_STATUS");
                    self.status(&data["requestId"]).await?;
                    if self.movie == "replaced" {
                        return Ok(String::new());
                    }
                }
                NAMESPACE => {
                    assert_eq!(frame.destination, TRANSPORT);
                    assert_eq!(data["type"], "HELLO");
                    assert_eq!(data["version"], 1);
                    assert!(data.get("media").is_none());
                    let nonce = data["nonce"].as_str().unwrap().to_string();
                    assert_eq!(nonce.len(), 32);
                    self.send(NAMESPACE,json!({"type":"READY","version":version,"height":1080,"kbps":3500,"nonce":nonce})).await?;
                    return Ok(nonce);
                }
                _ => bail!("Media sent before the receiver confirmed support"),
            }
        }
    }

    async fn load_with_subtitles(&mut self, request: &Value) -> Result<()> {
        self.load(request, 720.).await?;
        assert_eq!(request["activeTrackIds"], json!([1]));
        let track = &request["media"]["tracks"][0];
        assert_eq!(track["language"], "sv");
        let bytes = reqwest::Client::builder()
            .no_proxy()
            .build()?
            .get(track["trackContentId"].as_str().unwrap())
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        assert_eq!(&bytes[..], VTT);
        self.time = 720.;
        self.status(&request["requestId"]).await
    }
}

async fn web_receiver(listener: TcpListener, tls: TlsAcceptor, scenario: Scenario) -> Result<()> {
    let mut tv = Receiver::accept(&listener, &tls).await?;
    let nonce = tv
        .handshake(
            if scenario == Scenario::Unsupported {
                2
            } else {
                1
            },
            false,
        )
        .await?;
    let mut old_url = None;
    if scenario != Scenario::Unsupported {
        let request = tv.media_request().await?;
        let media = &request["media"];
        let data = &media["customData"]["kinora"];
        assert_eq!(media["metadata"]["images"][0]["url"], ART);
        assert_eq!(data["nonce"], nonce);
        assert_eq!(data["tracks"][0]["id"], 3);
        assert_eq!(data["kbps"], 3500);
        assert_eq!(data["jumps"][0]["kind"], "intro");
        if scenario == Scenario::Rejected {
            old_url = Some(media["contentId"].clone());
            tv.send(
                MEDIA,
                json!({"type":"LOAD_FAILED","requestId":request["requestId"]}),
            )
            .await?;
        } else {
            tv.load_with_subtitles(&request).await.context("LOAD tv")?;
            if matches!(scenario, Scenario::Rejoin | Scenario::Replaced) {
                let mut next = Receiver::accept(&listener, &tls).await?;
                next.time = 721.;
                next.movie = if scenario == Scenario::Replaced {
                    "replaced".to_owned()
                } else {
                    tv.movie
                };
                let response = next.handshake(1, true).await?;
                if scenario == Scenario::Replaced {
                    assert!(response.is_empty());
                    return Ok(());
                }
                assert_eq!(response, nonce);
                tv = next;
            }
            tv.send(
                NAMESPACE,
                json!({"type":"TRACK","nonce":"stale","audio":true,"id":3}),
            )
            .await?;
            tv.send(
                NAMESPACE,
                json!({"type":"TRACK","nonce":nonce,"audio":true,"id":99}),
            )
            .await?;
            tv.send(
                NAMESPACE,
                json!({"type":"BUFFER","nonce":nonce,"seconds":40.}),
            )
            .await?;
            tv.send(
                NAMESPACE,
                json!({"type":"SKIP","kind":"intro","nonce":nonce}),
            )
            .await?;
            loop {
                let command = tv.media_request().await.context("tv reading command")?;
                match command["type"].as_str() {
                    Some("GET_STATUS") => tv.status(&command["requestId"]).await?,
                    Some("SEEK") => {
                        assert_eq!(command["currentTime"], 754.);
                        assert_eq!(command["resumeState"], "PLAYBACK_PAUSE");
                        tv.time = 754.;
                        tv.status(&command["requestId"]).await?;
                        tv.send(
                            NAMESPACE,
                            json!({"type":"TRACK","nonce":nonce,"audio":true,"id":3}),
                        )
                        .await?;
                    }
                    Some("PAUSE") => {
                        assert_eq!(tv.time, 754.);
                        tv.time += 0.1;
                        tv.status(&command["requestId"]).await?;
                        let _ = tv.channel.read().await;
                        return Ok(());
                    }
                    _ => bail!("Unexpected media command"),
                }
            }
        }
    }
    let mut fallback = Receiver::accept(&listener, &tls).await?;
    let request = fallback.media_request().await?;
    let media = &request["media"];
    assert!(media.get("customData").is_none());
    assert!(media["metadata"].get("images").is_none());
    if let Some(old) = old_url {
        assert_eq!(media["contentId"], old);
    }
    fallback.load_with_subtitles(&request).await?;
    // Keep the connection alive until the sender actually saw our reply.
    loop {
        let command = fallback.media_request().await?;
        if command["type"] == "STOP" {
            fallback.state = "IDLE";
            return fallback.status(&command["requestId"]).await;
        }
    }
}

async fn exercise(scenario: Scenario) -> Result<()> {
    let tls = test_tls().await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("sample.mp4");
    std::fs::write(&file, b"movie")?;
    let movie = Movie {
        receiver: crate::Receiver {
            app_id: "1234abcd".into(),
            artwork: Some(ART.into()),
            swedish: true,
            jumps: vec![crate::Jump {
                kind: "intro".into(),
                start: 711.,
                end: 754.,
            }],
            tracks: vec![crate::TrackChoice {
                audio: true,
                id: 3,
                language: "sv".into(),
                selected: false,
                hearing_impaired: false,
                forced: false,
            }],
        },
        source: file.display().to_string(),
        title: "Test".into(),
        position: 720.,
        paused: true,
        subtitles: Some(crate::Subtitles {
            source: String::new(),
            index: None,
            language: "sv".into(),
            delay: 0.,
        }),
    };
    let sender = async {
        let fallback = std::cell::Cell::new(false);
        let mut session = Session::start(
            address,
            &movie,
            "video/mp4",
            Some(VTT.to_vec()),
            None,
            Some(3600.),
            |phase| {
                if phase == "default-receiver" {
                    fallback.set(true);
                }
            },
        )
        .await
        .context("sender start")?;
        assert_eq!(session.status.position, 720.);
        assert!(session.status.paused);
        if matches!(scenario, Scenario::Unsupported | Scenario::Rejected) {
            assert!(fallback.get() && session.link.is_none());
            session.stop_receiver().await?;
            return Ok(());
        }
        assert!(!fallback.get());
        assert!(session.link.as_ref().unwrap().caps.lower());
        if matches!(scenario, Scenario::Rejoin | Scenario::Replaced) {
            session.transport = "old-transport".into();
            let result = session.rejoin_once().await?;
            if scenario == Scenario::Replaced {
                assert_eq!(result, Some(SessionEnd::Stopped));
                return Ok(());
            }
            assert_eq!(result, None);
            assert_eq!(session.status.position, 721.);
            assert_eq!(session.transport, TRANSPORT);
        }
        let (_tx, mut rx) = mpsc::channel(1);
        let mut last = None;
        let mut buffered = false;
        let end = session
            .run(&mut rx, |status| {
                buffered |= status.ready_seconds == Some(40.);
                last = Some(status);
            })
            .await
            .context("sender loop")?;
        assert_eq!(end, SessionEnd::Audio(3));
        assert!(buffered);
        let last = last.unwrap();
        assert_eq!(last.ready_seconds, None);
        assert_eq!(last.position, 754.1);
        assert!(last.paused);
        Ok::<(), anyhow::Error>(())
    };
    timeout(Duration::from_secs(12), async {
        tokio::try_join!(sender, async {
            web_receiver(listener, tls, scenario).await.context("TV")
        })
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn refuse_old_protocol_before_load() -> Result<()> {
    exercise(Scenario::Unsupported).await
}
#[tokio::test]
async fn stock_retry_preserves_scene_captions_and_pause() -> Result<()> {
    exercise(Scenario::Rejected).await
}
#[tokio::test]
async fn tv_can_jump_and_change_tracks_only_for_this_movie() -> Result<()> {
    exercise(Scenario::Remote).await
}
#[tokio::test]
async fn rebind_new_transport_to_the_same_media_only() -> Result<()> {
    exercise(Scenario::Rejoin).await?;
    exercise(Scenario::Replaced).await
}
