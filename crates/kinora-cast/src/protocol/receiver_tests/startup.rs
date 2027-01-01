//! Linux loopback measurements. This receiver only acknowledges a LOAD
//! after fetching the selected scene, decoding a frame and checking its cue.
use super::*;
use crate::{Quality, Subtitles};
use reqwest::{Client, Url};
use std::path::Path;

async fn get(client: &Client, url: &Url, path: &str) -> Result<Vec<u8>> {
    Ok(client
        .get(url.join(path)?)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?
        .to_vec())
}

async fn picture(client: &Client, dir: &Path, load: &Value, minute: u32) -> Result<f64> {
    ensure!(load["type"] == "LOAD" && load["media"]["hlsVideoSegmentFormat"] == "fmp4");
    let start = load["currentTime"].as_f64().context("missing time")?;
    let url = Url::parse(load["media"]["contentId"].as_str().context("missing URL")?)?;
    let master = String::from_utf8(get(client, &url, "").await?)?;
    ensure!(
        master.contains("LANGUAGE=\"sv\"")
            && master.contains("index_vtt.m3u8")
            && master.ends_with("index.m3u8\n")
    );
    let (video, text) = tokio::try_join!(
        get(client, &url, "index.m3u8"),
        get(client, &url, "index_vtt.m3u8")
    )?;
    ensure!(String::from_utf8(video)?.contains("part000000.m4s"));
    ensure!(String::from_utf8(text)?.contains("part000000.vtt"));
    let (mut init, part, cue) = tokio::try_join!(
        get(client, &url, "init.mp4"),
        get(client, &url, "part000000.m4s"),
        get(client, &url, "part000000.vtt")
    )?;
    ensure!(
        String::from_utf8(cue)?.contains(&format!("Svenska {minute:02}:00")),
        "missing cue"
    );
    init.extend_from_slice(&part);
    let path = dir.join("first.mp4");
    tokio::fs::write(&path, init).await?;
    let frame = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"))
        .kill_on_drop(true)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-ss",
            &start.to_string(),
            "-frames:v",
            "1",
            "-vf",
            "crop=16:16:16:24",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .await?;
    let expected = match minute {
        0 => 96u8,
        12 => 160,
        29 => 255,
        _ => unreachable!(),
    };
    ensure!(
        frame.status.success()
            && frame.stdout.len() == 256
            && frame.stdout.iter().all(|v| v.abs_diff(expected) <= 12),
        "wrong picture at minute {minute}, LOAD time {start}, first pixel {:?}",
        frame.stdout.first()
    );
    Ok(start)
}

fn clock_conversion(
    source: &str,
    dir: &Path,
    minute: u32,
    paused: bool,
    quality: Quality,
) -> Result<Conversion> {
    let movie = Movie {
        receiver: Default::default(),
        source: source.into(),
        title: "Clock".into(),
        paused,
        position: f64::from(minute * 60),
        subtitles: Some(Subtitles {
            source: source.into(),
            index: Some(2),
            language: "sv".into(),
            delay: 0.,
        }),
    };
    let media = Media {
        quality,
        video: "h264".into(),
        audio: Some("aac".into()),
        width: 1280,
        height: 720,
        duration: Some(3660.),
        cache: dir.to_owned(),
        ..Default::default()
    };
    Ok(Conversion {
        plan: movie.plan(&media).context("expected HLS")?,
        media,
        movie,
        vtt: None,
        _bridge: None,
    })
}

async fn trial(
    tls: &TlsAcceptor,
    source: &str,
    minute: u32,
    paused: bool,
    quality: Quality,
) -> Result<Duration> {
    let dir = tempfile::tempdir()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, listener.local_addr()?.port());
    let client = Client::builder().no_proxy().build()?;
    let conversion = clock_conversion(source, dir.path(), minute, paused, quality)?;
    let movie = conversion.movie.clone();
    let begin = Instant::now();
    let sender = Session::start(
        address,
        &movie,
        HLS,
        None,
        Some(conversion),
        Some(3660.),
        |_| {},
    );
    let receiver = async {
        let mut tv = Receiver::accept(&listener, tls).await?;
        let load = tv.media_request().await?;
        tv.time = picture(&client, dir.path(), &load, minute).await?;
        let elapsed = begin.elapsed();
        tv.movie = load["media"]["contentId"].as_str().unwrap().into();
        if load["autoplay"] == true {
            ensure!(!paused);
            tv.state = "PLAYING";
        }
        tv.status(&load["requestId"]).await?;
        if !paused {
            while tv.state == "PAUSED" {
                let cmd = tv.media_request().await?;
                match cmd["type"].as_str() {
                    Some("PLAY") => tv.state = "PLAYING",
                    Some("GET_STATUS") => (),
                    _ => bail!("unexpected control command"),
                }
                tv.status(&cmd["requestId"]).await?;
            }
            tv.time += 0.1;
            tv.status(&json!(0)).await?;
        }
        Ok::<_, anyhow::Error>((tv, elapsed))
    };
    let (session, (_tv, elapsed)) = tokio::try_join!(sender, receiver)?;
    ensure!(
        session.status.paused == paused && (session.status.position - movie.position).abs() <= 1.
    );
    ensure!(session.relay.job.as_ref().unwrap().copy == (quality == Quality::Auto));
    Ok(elapsed)
}

#[tokio::test]
#[ignore = "requires KINORA_CAST_CLOCK"]
async fn cast_scene_matrix() -> Result<()> {
    let fixture = std::env::var("KINORA_CAST_CLOCK")?;
    let ip = Ipv4Addr::LOCALHOST.into();
    let source = Relay::start(ip, ip, fixture, "video/x-matroska", None).await?;
    let tls = test_tls().await?;
    for quality in [Quality::Auto, Quality::Mobile] {
        for minute in [0, 12, 29] {
            for paused in [false, true] {
                let elapsed = timeout(
                    Duration::from_secs(40),
                    trial(&tls, &source.movie, minute, paused, quality),
                )
                .await??;
                println!("{quality:?} minute={minute} paused={paused} {elapsed:?}");
            }
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "240 real FFmpeg starts, see docs/CAST.md"]
async fn cast_startup_matrix() -> Result<()> {
    let fixture = std::env::var("KINORA_CAST_CLOCK").context("generate the 720p fixture first")?;
    let tls = test_tls().await?;
    let ip = Ipv4Addr::LOCALHOST.into();
    let source = Relay::start(ip, ip, fixture, "video/x-matroska", None).await?;
    let mut passed = true;
    for quality in [Quality::Auto, Quality::Mobile] {
        let limit = if quality == Quality::Auto {
            5_000
        } else {
            10_000
        };
        for minute in [0, 12, 29] {
            for paused in [false, true] {
                let mut times = Vec::new();
                for attempt in 1..=20 {
                    let elapsed = timeout(
                        Duration::from_secs(35),
                        trial(&tls, &source.movie, minute, paused, quality),
                    )
                    .await
                    .with_context(|| format!("timeout on attempt {attempt}"))??;
                    times.push(elapsed.as_millis());
                }
                println!("{quality:?} minute={minute} paused={paused} ms={times:?}");
                times.sort_unstable();
                let within = times.iter().filter(|&&ms| ms <= limit).count();
                println!(
                    "{quality:?} minute={minute} paused={paused} within={within}/20 median={} p95={} max={}",
                    (times[9] + times[10]) / 2,
                    times[18],
                    times[19]
                );
                passed &= within >= 19;
            }
        }
    }
    ensure!(passed, "startup budget missed");
    Ok(())
}

#[tokio::test]
#[ignore = "four minutes of paced playback and pause, see docs/CAST.md"]
async fn cast_pause_and_sparse_subtitles() -> Result<()> {
    let fixture = std::env::var("KINORA_CAST_CLOCK")?;
    let ip = Ipv4Addr::LOCALHOST.into();
    let source = Relay::start(ip, ip, fixture, "video/x-matroska", None).await?;
    let dir = tempfile::tempdir()?;
    let c = clock_conversion(&source.movie, dir.path(), 58, false, Quality::Auto)?;
    let job = c.prepare(c.movie.position).await?;
    ensure!(job.copy);
    let mut relay = c.relay(ip, ip, job).await?;
    let url = Url::parse(&relay.movie)?;
    let job = relay.job.as_mut().unwrap();
    let vod = job.vod.unwrap();
    let mut client = Client::builder().no_proxy().build()?;
    let mut tick = interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut previous = None;
    let mut returned = false;
    for second in 0..=126 {
        let position = job.start + f64::from(second);
        if second == 10 {
            // Keep the producer bounded while no new requests arrive.
            let frozen = position - 1.;
            for _ in 0..120 {
                tick.tick().await;
                job.check()?;
                job.maintain(frozen).await?;
            }
            ensure!(
                (48.0..65.0).contains(&(job.ready_until - frozen)),
                "unbounded or empty pause buffer"
            );
            // Discard the receiver's HTTP connection and retry the last part.
            client = Client::builder().no_proxy().build()?;
            let (id, bytes) = previous.as_ref().unwrap();
            ensure!(&get(&client, &url, &format!("part{id:06}.m4s")).await? == bytes);
        }
        tick.tick().await;
        job.check()?;
        job.maintain(position).await?;
        let id = vod.index_at(position).context("missing VOD segment")?;
        if previous.as_ref().is_some_and(|(last, _)| *last == id) {
            continue;
        }
        let video = get(&client, &url, &format!("part{id:06}.m4s")).await?;
        ensure!(!video.is_empty());
        previous = Some((id, video));
        let cue = String::from_utf8(get(&client, &url, &format!("part{id:06}.vtt")).await?)?;
        ensure!(cue.starts_with("WEBVTT") && !cue.contains("English"));
        if second < 115 {
            ensure!(!cue.contains("-->"), "stale cue");
        } else if (120..=122).contains(&second) {
            ensure!(cue.contains("Svenska 60:00"), "missing cue after the pause");
            returned = true;
        }
    }
    ensure!(returned && !job.dir.path().join("part000000.m4s").exists());
    Ok(())
}

/// Compare the real sender-side software conversion with the same server
/// fixture. Opt in by providing the directory produced by the server test.
#[tokio::test]
#[ignore = "uses the generated KINORA_CAST_BENCH fixture"]
async fn compare_sender_conversion() -> Result<()> {
    let root = std::env::var_os("KINORA_CAST_BENCH").context("benchmark fixture")?;
    let dir = Path::new(&root);
    let movie = Movie {
        receiver: Default::default(),
        source: dir.join("input.mkv").to_string_lossy().into_owned(),
        title: "Clip".into(),
        position: 0.,
        paused: false,
        subtitles: None,
    };
    let media = Media {
        quality: Quality::Mobile,
        video: "h264".into(),
        audio: Some("aac".into()),
        height: 720,
        width: 1280,
        duration: Some(10.),
        cache: dir.to_owned(),
        ..Default::default()
    };
    let plan = Plan {
        height: Some(720),
        encode_audio: true,
        fmp4: false,
    };
    let conversion = Conversion {
        media,
        plan,
        movie,
        vtt: None,
        _bridge: None,
    };
    let begin = Instant::now();
    let job = conversion.prepare(0.).await?;
    let mut buffer = 0.0_f64;
    let mut stalls = 0.0_f64;
    let mut startup = 0.;
    let mut bytes = Vec::new();
    let mut network = 0.0_f64;
    for (i, bps) in [10_000_000, 10_000_000, 2_000_000, 2_000_000, 10_000_000]
        .into_iter()
        .enumerate()
    {
        let file = job.dir.path().join(format!("part{i:06}.ts"));
        timeout(Duration::from_secs(10), async {
            while !file.is_file() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        let data = tokio::fs::read(file).await?;
        let finished =
            network.max(begin.elapsed().as_secs_f64()) + data.len() as f64 * 8. / bps as f64;
        if i == 0 {
            startup = finished;
        } else {
            let time = finished - network;
            stalls += (time - buffer).max(0.);
            buffer = (buffer - time).max(0.);
        }
        network = finished;
        buffer += 2.;
        bytes.extend(data);
    }
    eprintln!(
        "Sender startup {startup:.3} s, simulated stalls {stalls:.3} s, bytes {}",
        bytes.len()
    );
    std::fs::write(dir.join("sender.ts"), bytes)?;
    Ok(())
}

/// Exercise a full hour of the real HLS reader. The client follows media
/// time as quickly as FFmpeg produces it, including on slow machines.
#[tokio::test]
#[ignore = "requires KINORA_CAST_CLOCK, real time unless using an accelerated test encoder"]
async fn sender_episode() -> Result<()> {
    let fixture = std::env::var("KINORA_CAST_CLOCK")?;
    let ip = Ipv4Addr::LOCALHOST.into();
    let source = Relay::start(ip, ip, fixture, "video/x-matroska", None).await?;
    let dir = tempfile::tempdir()?;
    let c = clock_conversion(&source.movie, dir.path(), 0, false, Quality::Auto)?;
    let job = c.prepare(0.).await?;
    let mut relay = c.relay(ip, ip, job).await?;
    let url = Url::parse(&relay.movie)?;
    let job = relay.job.as_mut().unwrap();
    let vod = job.vod.unwrap();
    let mut client = Client::builder().no_proxy().build()?;
    let mut recovered = get(&client, &url, "init.mp4").await?;
    let mut online = None;
    let mut parts = 0;
    for second in (0..=3602).step_by(2) {
        let position = job.start + f64::from(second);
        let id = vod.index_at(position).context("missing part")?;
        if id == 0 && parts > 0 {
            continue;
        }
        job.check()?;
        job.maintain(position).await?;
        let path = format!("part{id:06}.m4s");
        let bytes = get(&client, &url, &path)
            .await
            .with_context(|| format!("video {id}"))?;
        ensure!(!bytes.is_empty());
        // Keep enough previous fragments for the longest GOP. A successful
        // HTTP retry alone does not establish that the receiver can decode.
        if (1728..1740).contains(&second) {
            recovered.extend_from_slice(&bytes);
        }
        if matches!(second, 60 | 2528) {
            drop(client);
            tokio::time::sleep(Duration::from_secs(5)).await;
            client = Client::builder().no_proxy().build()?;
            ensure!(
                get(&client, &url, &path).await? == bytes,
                "changed video after outage at {second}"
            );
        }
        if second == 1740 {
            tokio::time::sleep(Duration::from_secs(5)).await;
            online = Some(Instant::now());
            client = Client::builder().no_proxy().build()?;
            let retry = get(&client, &url, &path).await?;
            ensure!(retry == bytes);
            recovered.extend_from_slice(&retry);
        }
        let cue = String::from_utf8(get(&client, &url, &format!("part{id:06}.vtt")).await?)?;
        ensure!(cue.starts_with("WEBVTT") && !cue.contains("English"));
        if matches!(second, 0 | 720 | 900 | 1740 | 1920 | 3600) {
            ensure!(
                cue.contains(&format!("Svenska {:02}:00", second / 60)),
                "missing cue at {second}: {cue}"
            );
        }
        if let Some(start) = online.take() {
            let path = dir.path().join("received.mp4");
            tokio::fs::write(&path, &recovered).await?;
            let decoded = tokio::process::Command::new(kinora_media::tool_path("ffmpeg"))
                .kill_on_drop(true)
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(path)
                .args([
                    "-vf",
                    "crop=16:16:16:24",
                    "-pix_fmt",
                    "gray",
                    "-f",
                    "rawvideo",
                    "-",
                ])
                .output()
                .await?;
            ensure!(
                decoded.status.success()
                    && decoded
                        .stdout
                        .as_chunks::<256>()
                        .0
                        .iter()
                        .any(|pixels| pixels.iter().all(|v| *v >= 243)),
                "missing 29:00 marker after retry"
            );
            eprintln!(
                "recovered picture and subtitles after {:?}",
                start.elapsed()
            );
            ensure!(start.elapsed() < Duration::from_secs(10));
        }
        parts += 1;
        if parts % 300 == 0 {
            eprintln!("checked {parts} parts");
        }
    }
    ensure!(parts >= 1800 && !job.dir.path().join("part000000.m4s").exists());
    Ok(())
}
