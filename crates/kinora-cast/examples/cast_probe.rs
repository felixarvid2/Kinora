//! Exercise the real LAN relay and Cast V2 sender with the generated fixture in docs/CAST.md.
use anyhow::{Context, Result, ensure};
use kinora_cast::{Control, Media, Movie, Subtitles};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let ip = args
        .next()
        .context("missing receiver IPv4 address")?
        .parse()?;
    let source = args.next().context("missing test.mkv")?;
    let source = if source.starts_with("http://127.0.0.1:") {
        source
    } else {
        std::fs::canonicalize(source)?.display().to_string()
    };
    let options = args.collect::<Vec<_>>();
    let hevc = options.iter().any(|s| s == "--hevc");
    let long = options.iter().any(|s| s == "--long");
    let watch = if long { 140. } else { 12. };
    let dir = tempfile::tempdir()?;
    let movie = Movie {
        title: "Kinora Cast test".into(),
        position: if long { 79. } else { 2226. },
        paused: false,
        subtitles: Some(Subtitles {
            source: source.clone(),
            index: Some(3),
            language: "eng".into(),
            delay: 0.,
        }),
        source,
    };
    let media = Media {
        video: if hevc { "hevc" } else { "h264" }.into(),
        audio: Some(if hevc { "ac3" } else { "aac" }.into()),
        channels: Some(if hevc { 6 } else { 2 }),
        height: if long { 180 } else { 96 },
        width: if long { 320 } else { 160 },
        video_index: Some(0),
        audio_index: Some(1),
        duration: Some(if long { 279. } else { 2272. }),
        cache: dir.path().to_owned(),
        ..Default::default()
    };
    let session = movie
        .cast_with_progress(ip, media, |phase| println!("{phase}"))
        .await?;
    println!("ready {:?}", session.status);
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let mut last = movie.position;
    let mut advanced = false;
    tokio::time::timeout(
        Duration::from_secs(watch as u64 + 40),
        session.run(&mut rx, |status| {
            println!("{status:?}");
            if !status.paused && !status.buffering && status.position > last {
                advanced |= status.position > movie.position + watch;
                last = status.position;
                if advanced {
                    let _ = tx.try_send(Control::Stop);
                }
            }
        }),
    )
    .await??;
    ensure!(advanced, "No playback progress");
    Ok(())
}
