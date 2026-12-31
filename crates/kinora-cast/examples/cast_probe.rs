//! Exercise the real LAN relay and Cast V2 sender with the generated fixture in docs/CAST.md.
use anyhow::{Context, Result, ensure};
use kinora_cast::{Control, Media, Movie, Quality, SessionEnd, Subtitles};
use std::time::{Duration, Instant};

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
    let value = |name: &str| -> Result<Option<f64>> {
        let Some(input) = options.iter().find_map(|s| s.strip_prefix(name)) else {
            return Ok(None);
        };
        let number = input.parse::<f64>()?;
        ensure!((0.0..=86400.).contains(&number), "Invalid {name} time");
        Ok(Some(number))
    };
    let position = value("--start=")?.unwrap_or(if long { 79. } else { 2226. });
    let duration = value("--duration=")?.unwrap_or(if long { 279. } else { 2272. });
    let watch = value("--watch=")?.unwrap_or(if long { 140. } else { 12. });
    let seek = value("--seek=")?;
    let finish = options.iter().any(|s| s == "--finish");
    let paused = options.iter().any(|s| s == "--paused");
    let quality = if options.iter().any(|s| s == "--720p") {
        Quality::Mobile
    } else {
        Quality::Auto
    };
    let goal = seek.unwrap_or(position);
    ensure!(
        position < duration && goal < duration,
        "Start outside movie"
    );
    ensure!(finish || goal + watch < duration, "Not enough video left");
    let dir = tempfile::tempdir()?;
    let movie = Movie {
        receiver: Default::default(),
        title: "Kinora Cast test".into(),
        position,
        paused,
        subtitles: (!options.iter().any(|s| s == "--no-text")).then(|| Subtitles {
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
        duration: Some(duration),
        quality,
        cache: dir.path().to_owned(),
        ..Default::default()
    };
    let started = Instant::now();
    let progress = |phase: &'static str| println!("{:?} {phase}", started.elapsed());
    let session = movie.cast_with_progress(ip, media, progress).await?;
    println!("{:?} ready {:?}", started.elapsed(), session.status);
    ensure!(session.status.paused == paused, "Wrong initial pause state");
    ensure!(
        (position - 0.75..=position + 3.).contains(&session.status.position),
        "Wrong start position"
    );
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    if paused {
        tx.send(Control::Pause(false)).await?;
    }
    let watch = if finish { duration - goal } else { watch };
    let mut sent = seek.is_none();
    let mut reached = sent && !paused;
    let mut completed = false;
    let end = tokio::time::timeout(
        Duration::from_secs(watch.ceil() as u64 + 70),
        session.run(&mut rx, |s| {
            println!("{:?} {s:?}", started.elapsed());
            if s.buffering || s.paused {
                return;
            }
            if !sent {
                if s.position >= position + 2. {
                    sent = tx.try_send(Control::Seek(goal)).is_ok();
                }
                return;
            }
            reached |= (goal - 0.75..=goal + 3.).contains(&s.position);
            if reached && !finish && s.position >= goal + watch {
                completed = true;
                let _ = tx.try_send(Control::Stop);
            }
        }),
    )
    .await??;
    ensure!(sent && reached, "The TV never reached the requested scene");
    if finish {
        ensure!(end == SessionEnd::Finished, "Did not finish the movie");
    } else {
        ensure!(completed, "Playback stopped early");
    }
    Ok(())
}
