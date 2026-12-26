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
    let hevc = args.next().is_some_and(|s| s == "--hevc");
    let dir = tempfile::tempdir()?;
    let movie = Movie {
        title: "Kinora Cast test".into(),
        position: 2226.,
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
        height: 96,
        width: 160,
        video_index: Some(0),
        audio_index: Some(1),
        duration: Some(2272.),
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
        Duration::from_secs(40),
        session.run(&mut rx, |status| {
            println!("{status:?}");
            if !status.paused && !status.buffering && status.position > last {
                advanced |= status.position > movie.position + 12.;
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
