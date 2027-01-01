//! Plays real files through libmpv with no audio/video output.
//! Requires libmpv and the `ffmpeg` executable (used to create fixtures).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use kinora_playback::{
    EndReason, LoadOptions, PlaybackSnapshot, Player, PlayerConfig, PlayerEvent, TrackKind,
};

/// A 6 second clip with two audio tracks (English, Swedish), an embedded
/// English subtitle track and two chapters, plus an external Swedish .srt.
fn fixture(dir: &Path) -> (PathBuf, PathBuf) {
    let srt = dir.join("subs.srt");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:05,000\nHello\n").unwrap();
    let meta = dir.join("chapters.txt");
    std::fs::write(
        &meta,
        ";FFMETADATA1\ntitle=Fixture Film\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=3000\ntitle=Opening\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=3000\nEND=6000\ntitle=Ending\n",
    )
    .unwrap();
    let ext_srt = dir.join("clip.sv.srt");
    std::fs::write(&ext_srt, "1\n00:00:01,000 --> 00:00:04,000\nHej\n").unwrap();
    let out = dir.join("clip.mkv");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=6",
        ])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=6"])
        .args(["-f", "lavfi", "-i", "sine=frequency=660:duration=6"])
        .arg("-i")
        .arg(&srt)
        .arg("-i")
        .arg(&meta)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:a",
            "-map",
            "3:s",
            "-map_metadata",
            "4",
            "-map_chapters",
            "4",
        ])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
            "-c:s",
            "srt",
        ])
        .args([
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=swe",
            "-metadata:s:s:0",
            "language=eng",
        ])
        .arg(&out)
        .status()
        .expect("ffmpeg must be installed to run playback tests");
    assert!(status.success(), "ffmpeg failed to build the fixture");
    (out, ext_srt)
}

fn player(dir: &Path) -> (Player, Receiver<PlayerEvent>) {
    let (tx, rx) = channel();
    let p = Player::new(PlayerConfig::headless(dir.to_path_buf()), move |e| {
        let _ = tx.send(e);
    })
    .expect("libmpv must be available");
    (p, rx)
}

/// How long an answer may take; a busy machine needs more than a moment.
const PATIENCE: Duration = Duration::from_secs(20);

/// Wait until `pred` holds for the latest state, returning it.
fn wait_state(
    rx: &Receiver<PlayerEvent>,
    what: &str,
    pred: impl Fn(&PlaybackSnapshot) -> bool,
) -> PlaybackSnapshot {
    let deadline = Instant::now() + PATIENCE;
    let mut last = Vec::new();
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(PlayerEvent::State(s)) if pred(&s) => return s,
            Ok(PlayerEvent::State(s)) => {
                last.push(format!(
                    "{:.3} s paused {} idle {}",
                    s.position, s.paused, s.idle
                ));
            }
            Ok(other) => last.push(format!("{other:?}")),
            Err(_) => {}
        }
    }
    let seen = last.len().saturating_sub(12);
    panic!("timed out waiting for {what}; last: {:#?}", &last[seen..]);
}

fn wait_event(
    rx: &Receiver<PlayerEvent>,
    what: &str,
    pred: impl Fn(&PlayerEvent) -> bool,
) -> PlayerEvent {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(200))
            && pred(&e)
        {
            return e;
        }
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn first_video_frame_is_reported_once_even_when_paused_and_seeked() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let loc = clip.to_str().unwrap();
    p.load(
        loc,
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    wait_event(
        &rx,
        "first decoded frame",
        |e| matches!(e, PlayerEvent::FirstFrame { location } if location == loc),
    );
    p.seek_to(2.).unwrap();
    wait_event(&rx, "seek", |e| {
        assert!(!matches!(e, PlayerEvent::FirstFrame { .. }));
        matches!(e, PlayerEvent::State(s) if s.position >= 1.9)
    });
    p.stop().unwrap();
    wait_event(&rx, "end", |e| {
        assert!(!matches!(e, PlayerEvent::FirstFrame { .. }));
        matches!(e, PlayerEvent::Ended { .. })
    });
}

#[test]
fn plays_seeks_and_reports_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, ext_srt) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let loc = clip.to_str().unwrap();

    p.load(
        loc,
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    wait_event(&rx, "file loaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    let s = wait_state(&rx, "tracks, duration and title", |s| {
        s.duration.is_some()
            && s.tracks.len() >= 4
            && s.media_title.as_deref() == Some("Fixture Film")
            // Width and height are observed separately; wait for both.
            && s.width.is_some()
            && s.height.is_some()
    });
    assert!(
        (s.duration.unwrap() - 6.0).abs() < 0.2,
        "duration {:?}",
        s.duration
    );
    assert_eq!(s.media_title.as_deref(), Some("Fixture Film"));
    assert!(s.has_video);
    assert_eq!((s.width, s.height), (Some(320), Some(240)));
    let audio: Vec<_> = s
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    assert_eq!(audio.len(), 2);
    assert_eq!(audio[1].language.as_deref(), Some("swe"));
    let embedded = s
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Subtitle)
        .unwrap();
    assert_eq!(embedded.language.as_deref(), Some("eng"));
    assert_eq!(s.chapters.len(), 2);
    assert_eq!(s.chapters[1].title.as_deref(), Some("Ending"));
    assert!(s.paused);

    // Seeking while paused.
    p.seek_to(4.0).unwrap();
    // mpv can publish the new time before the chapter change.
    wait_state(&rx, "seek to 4s in the second chapter", |s| {
        (s.position - 4.0).abs() < 0.2 && s.chapter == Some(1)
    });

    // Track selection and delays.
    p.set_audio_track(Some(2)).unwrap();
    wait_state(&rx, "audio track 2", |s| s.audio_track == Some(2));
    p.set_subtitle_track(None).unwrap();
    wait_state(&rx, "subtitles off", |s| s.subtitle_track.is_none());
    p.add_subtitle(ext_srt.to_str().unwrap()).unwrap();
    let s = wait_state(&rx, "external subtitle", |s| {
        s.tracks.iter().any(|t| t.external) && s.subtitle_track.is_some()
    });
    assert!(
        s.tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .count()
            >= 2
    );
    // The Cast sender needs the local sidecar path or embedded stream index.
    assert!(
        s.tracks
            .iter()
            .any(|t| t.external_filename.as_deref() == ext_srt.to_str())
    );
    assert!(
        s.tracks
            .iter()
            .any(|t| t.kind == TrackKind::Subtitle && !t.external && t.ff_index.is_some())
    );
    p.set_subtitle_delay(0.5).unwrap();
    p.set_audio_delay(-0.25).unwrap();
    wait_state(&rx, "delays", |s| {
        s.subtitle_delay == 0.5 && s.audio_delay == -0.25
    });

    // Speed, volume, aspect, A-B loop.
    p.set_speed(1.5).unwrap();
    p.set_volume(40.0).unwrap();
    p.set_muted(true).unwrap();
    p.set_aspect("16:9").unwrap();
    assert!(p.set_aspect("wide").is_err());
    assert!(p.set_speed(50.0).is_err());
    wait_state(&rx, "speed/volume/aspect", |s| {
        s.speed == 1.5 && s.volume == 40.0 && s.muted && s.aspect_override == "16:9"
    });
    p.set_aspect("no").unwrap();
    wait_state(&rx, "aspect reset", |s| s.aspect_override == "no");
    p.cycle_ab_loop().unwrap();
    wait_state(&rx, "A point", |s| s.ab_loop_a.is_some());
    p.clear_ab_loop().unwrap();
    wait_state(&rx, "loop cleared", |s| s.ab_loop_a.is_none());

    // Frame stepping plays one frame and pauses again. (With `vo=null` mpv
    // does not advance `time-pos` for a single frame, so only the
    // unpause/pause cycle is checked here.)
    p.frame_step().unwrap();
    wait_state(&rx, "frame step runs", |s| !s.paused);
    wait_state(&rx, "frame step pauses", |s| s.paused);

    // Chapter navigation.
    p.set_chapter(0).unwrap();
    wait_state(&rx, "chapter 0", |s| s.position < 0.5);

    // Play to the end.
    p.set_speed(4.0).unwrap();
    p.play().unwrap();
    match wait_event(&rx, "end of file", |e| {
        matches!(e, PlayerEvent::Ended { .. })
    }) {
        PlayerEvent::Ended {
            location,
            reason,
            position,
            ..
        } => {
            assert_eq!(location, loc);
            assert_eq!(reason, EndReason::Eof);
            assert!(position > 5.0, "position at end {position}");
        }
        _ => unreachable!(),
    }
    wait_state(&rx, "idle", |s| s.idle && s.location.is_none());
}

#[test]
fn resumes_from_start_position_and_restores_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let opts = LoadOptions {
        start: Some(3.5),
        paused: true,
        audio_track: Some(Some(2)),
        subtitle_track: Some(None),
        subtitle_delay: 1.25,
        ..Default::default()
    };
    p.load(clip.to_str().unwrap(), opts).unwrap();
    let s = wait_state(&rx, "resumed", |s| {
        s.duration.is_some()
            && (s.position - 3.5).abs() < 0.2
            && s.audio_track == Some(2)
            && s.subtitle_delay == 1.25
    });
    assert_eq!(s.subtitle_track, None);

    // A stop reports where playback was.
    p.stop().unwrap();
    match wait_event(&rx, "stopped", |e| matches!(e, PlayerEvent::Ended { .. })) {
        PlayerEvent::Ended {
            reason, position, ..
        } => {
            assert_eq!(reason, EndReason::Stopped);
            assert!((position - 3.5).abs() < 0.3);
        }
        _ => unreachable!(),
    }

    // The next file starts from the beginning: `start` is per file.
    p.load(
        clip.to_str().unwrap(),
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    wait_event(&rx, "file loaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    let s = wait_state(&rx, "start at 0", |s| s.duration.is_some());
    assert!(s.position < 0.2, "position {}", s.position);
}

#[test]
fn a_replacement_stream_seeks_under_the_same_episode_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let key = "kinora-stream://v1/test/series/show/2/1";
    p.load(
        key,
        LoadOptions {
            paused: true,
            start: Some(3.0),
            stream_url: Some(clip.display().to_string()),
            title: Some("Show · S02E01".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let s = wait_state(&rx, "resumed stream", |s| {
        s.paused && (s.position - 3.0).abs() < 0.2 && !s.tracks.is_empty()
    });
    assert_eq!(s.location.as_deref(), Some(key));
}

#[test]
fn a_stream_url_plays_under_the_location_it_stands_for() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let location = "smb://nas.local/media/Fixture Film.mkv";
    p.load(
        location,
        LoadOptions {
            paused: true,
            stream_url: Some(clip.to_str().unwrap().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    match wait_event(&rx, "file loaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    }) {
        PlayerEvent::FileLoaded { location: l } => assert_eq!(l, location),
        _ => unreachable!(),
    }
    let s = wait_state(&rx, "duration", |s| s.duration.is_some());
    assert_eq!(s.location.as_deref(), Some(location));
}

#[test]
fn a_given_title_replaces_the_files_own_and_is_cleared_after() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let path = clip.to_str().unwrap();
    p.load(
        path,
        LoadOptions {
            paused: true,
            title: Some("Harbour Lights".into()),
            ..Default::default()
        },
    )
    .unwrap();
    wait_state(&rx, "the given title", |s| {
        s.media_title.as_deref() == Some("Harbour Lights")
    });
    p.load(
        path,
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    let s = wait_state(&rx, "mpv's own title", |s| {
        s.duration.is_some() && s.media_title.is_some()
    });
    assert_ne!(s.media_title.as_deref(), Some("Harbour Lights"));
}

/// A one-file HTTP server that answers 401 unless the request carries
/// `Authorization: Bearer secret`; returns its URL.
fn guarded_server(file: std::path::PathBuf) -> String {
    use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/clip.mkv", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let file = file.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut stream = stream;
                let (mut authorised, mut from) = (false, 0u64);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if lower == "authorization: bearer secret" {
                        authorised = true;
                    }
                    if let Some(r) = lower.strip_prefix("range: bytes=") {
                        from = r.split('-').next().unwrap_or("0").parse().unwrap_or(0);
                    }
                }
                if !authorised {
                    let _ = stream.write_all(
                        b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    );
                    return;
                }
                let mut f = std::fs::File::open(&file).unwrap();
                let len = f.metadata().unwrap().len();
                f.seek(SeekFrom::Start(from)).unwrap();
                let mut body = Vec::new();
                f.read_to_end(&mut body).unwrap();
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\ncontent-type: video/x-matroska\r\naccept-ranges: bytes\r\ncontent-range: bytes {from}-{}/{len}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    len - 1,
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    url
}

#[test]
fn http_headers_are_sent_for_one_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let url = guarded_server(clip);
    let (p, rx) = player(dir.path());
    p.load(
        &url,
        LoadOptions {
            paused: true,
            http_headers: vec!["Authorization: Bearer secret".into()],
            ..Default::default()
        },
    )
    .unwrap();
    wait_state(&rx, "the guarded file to open", |s| {
        s.duration.is_some_and(|d| d > 0.0)
    });
    // The next file gets no header: the same URL is refused now.
    p.load(&url, LoadOptions::default()).unwrap();
    match wait_event(&rx, "the refusal", |e| {
        matches!(
            e,
            PlayerEvent::Ended {
                reason: EndReason::Error,
                ..
            }
        )
    }) {
        PlayerEvent::Ended { location, .. } => assert_eq!(location, url),
        _ => unreachable!(),
    }
    let bad = LoadOptions {
        http_headers: vec!["X-A: 1,2".into()],
        ..Default::default()
    };
    assert!(p.load(&url, bad).is_err());
}

#[test]
fn reports_unplayable_files() {
    let dir = tempfile::tempdir().unwrap();
    let bogus = dir.path().join("broken.mkv");
    std::fs::write(&bogus, b"this is not a video").unwrap();
    let (p, rx) = player(dir.path());
    p.load(bogus.to_str().unwrap(), LoadOptions::default())
        .unwrap();
    match wait_event(&rx, "error", |e| matches!(e, PlayerEvent::Ended { .. })) {
        PlayerEvent::Ended {
            reason, location, ..
        } => {
            assert_eq!(reason, EndReason::Error);
            assert!(location.ends_with("broken.mkv"));
        }
        _ => unreachable!(),
    }
    assert!(p.load("  ", LoadOptions::default()).is_err());
    // The player still works afterwards.
    assert!(p.is_alive());
}

#[test]
fn plays_audio_only_files() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.flac");
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=2",
            "-metadata",
            "title=Test Tone",
        ])
        .arg(&song)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let (p, rx) = player(dir.path());
    p.load(song.to_str().unwrap(), LoadOptions::default())
        .unwrap();
    let s = wait_state(&rx, "audio loaded", |s| {
        s.duration.is_some()
            && !s.tracks.is_empty()
            && s.media_title.as_deref() == Some("Test Tone")
    });
    assert!(!s.has_video);
    wait_event(&rx, "end", |e| {
        matches!(
            e,
            PlayerEvent::Ended {
                reason: EndReason::Eof,
                ..
            }
        )
    });
}

/// An HLS stream started 3 seconds into the clip, keeping its timestamps,
/// as a Kinora server makes one.
fn hls_from_three_seconds(clip: &Path, dir: &Path) -> PathBuf {
    let out = dir.join("hls");
    std::fs::create_dir_all(&out).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-ss", "3", "-copyts", "-i"])
        .arg(clip)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
        ])
        .args(["-c:a", "aac", "-muxdelay", "0", "-muxpreload", "0"])
        .args(["-f", "hls", "-hls_time", "2", "-hls_list_size", "0"])
        .arg(out.join("index.m3u8"))
        .status()
        .unwrap();
    assert!(status.success());
    out.join("index.m3u8")
}

#[test]
fn a_stream_started_part_way_reports_film_time() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let playlist = hls_from_three_seconds(&clip, dir.path());
    let (p, rx) = player(dir.path());
    p.load(
        "kinora-test://film",
        LoadOptions {
            stream_url: Some(playlist.to_string_lossy().into_owned()),
            absolute_time: true,
            duration: Some(6.0),
            ..Default::default()
        },
    )
    .unwrap();
    let s = wait_state(&rx, "playback past the start", |s| s.position > 3.2);
    assert_eq!(
        s.duration,
        Some(6.0),
        "the known length, not the stream's 3 s"
    );
    assert!(s.position < 6.0, "{}", s.position);
    // How much the stream itself holds, so a seek past it can restart it.
    assert!(
        p.stream_length().is_some_and(|l| (l - 3.0).abs() < 0.5),
        "{:?}",
        p.stream_length()
    );

    // The next file counts from its first frame again.
    p.load(
        &playlist.to_string_lossy(),
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    let own = playlist.to_string_lossy().into_owned();
    let s = wait_state(&rx, "the stream on its own", |s| {
        s.location.as_deref() == Some(own.as_str()) && s.duration.is_some_and(|d| d < 4.0)
    });
    assert!(s.position < 1.0, "{}", s.position);
}

/// Older mpv (0.37) forgets a step asked for during a seek or an audio track
/// change, and would play on. Newer mpv (0.42) may stay paused all along.
#[test]
fn a_frame_step_right_after_a_seek_ends_paused() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    p.load(
        clip.to_str().unwrap(),
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    wait_state(&rx, "loaded", |s| s.width.is_some() && s.duration.is_some());
    // Paused near `from`, and still at the same place a little later. A film
    // that plays on never is.
    let stands_still_at = |what: &str, from: f64| {
        let started = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let a = p.snapshot();
            std::thread::sleep(Duration::from_millis(200));
            let b = p.snapshot();
            if a.paused
                && b.paused
                && a.position == b.position
                && (from - 0.02..from + 0.5).contains(&b.position)
            {
                return;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "{what}: at {} s, paused {}",
                b.position,
                b.paused
            );
        }
    };
    for i in 0..4 {
        p.seek_to(1.0).unwrap();
        stands_still_at("seek to 1 s", 1.0);
        let from = if i % 2 == 0 {
            p.seek_to(2.0).unwrap();
            2.0
        } else {
            p.set_audio_track(Some(1 + i / 2)).unwrap();
            1.0
        };
        p.frame_step().unwrap();
        stands_still_at(&format!("step {i}"), from);
    }
    // Playing afterwards is not taken for a step.
    while rx.try_recv().is_ok() {}
    p.play().unwrap();
    wait_state(&rx, "plays on", |s| !s.paused && s.position > 2.5);
}

/// Screenshots without mpv's PNG encoder, as on Android.
#[test]
fn a_screenshot_can_be_written_without_mpvs_encoder() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let mut config = PlayerConfig::headless(dir.path().to_path_buf());
    config.own_screenshots = true;
    let (tx, rx) = channel();
    let player = Player::new(config, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    assert!(player.screenshot(true).is_err(), "nothing plays");
    let options = LoadOptions {
        paused: true,
        ..Default::default()
    };
    player.load(clip.to_str().unwrap(), options).unwrap();
    wait_state(&rx, "the clip opens", |s| {
        s.width == Some(320) && s.has_video
    });
    // The first frame may be a moment behind its size.
    let until = Instant::now() + Duration::from_secs(10);
    let path = loop {
        match player.screenshot(true) {
            Ok(path) => break path,
            Err(e) if Instant::now() > until => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let png = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = png.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (320, 240));
    let colours: std::collections::HashSet<_> = pixels.as_chunks::<3>().0.iter().collect();
    assert!(colours.len() > 20, "{} colours", colours.len());
}

#[test]
fn a_film_goes_on_without_its_video_and_gets_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let song = dir.path().join("song.m4a");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .args(["sine=frequency=440:duration=6", "-c:a", "aac"])
        .arg(&song)
        .status()
        .unwrap();
    assert!(made.success());
    let (p, rx) = player(dir.path());
    let load = |f: &Path, paused| {
        p.load(
            f.to_str().unwrap(),
            LoadOptions {
                paused,
                ..Default::default()
            },
        )
        .unwrap()
    };

    load(&clip, false);
    wait_state(&rx, "the film plays", |s| {
        s.width.is_some() && s.position > 0.3
    });
    p.hide_video().unwrap();
    // As when the surface goes and comes again in the meantime.
    p.hide_video().unwrap();
    let from = p.snapshot().position;
    let s = wait_state(&rx, "the sound goes on without a picture", |s| {
        s.width.is_none() && s.position > from + 0.5
    });
    assert!(s.has_video && s.video_track == Some(1), "still a film");

    // Paused, as a phone does it, the film comes back where it was.
    p.pause().unwrap();
    wait_state(&rx, "it pauses", |s| s.paused);
    let at = p.snapshot().position;
    p.show_video().unwrap();
    let s = wait_state(&rx, "the picture is back", |s| s.width.is_some());
    assert!(s.has_video && s.paused, "{s:?}");
    assert!((s.position - at).abs() < 0.3, "{} not {at}", s.position);
    p.play().unwrap();
    wait_state(&rx, "it plays on", |s| s.position > at + 0.3);

    // A song that starts meanwhile is no film, and the next film is one.
    p.hide_video().unwrap();
    load(&song, false);
    let s = wait_state(&rx, "the song plays", |s| {
        s.position > 0.3 && s.location.as_deref() == song.to_str()
    });
    assert!(!s.has_video);
    p.show_video().unwrap();
    load(&clip, true);
    let s = wait_state(&rx, "the film has its picture", |s| {
        s.width.is_some() && s.has_video
    });
    assert_eq!(s.video_track, Some(1));
}

#[test]
fn a_film_without_sound_waits_for_its_video() {
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("silent.mkv");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .args(["testsrc2=size=320x240:rate=25:duration=6"])
        .args(["-c:v", "libx264", "-preset", "ultrafast"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(made.success());
    let (p, rx) = player(dir.path());
    p.load(clip.to_str().unwrap(), LoadOptions::default())
        .unwrap();
    wait_state(&rx, "the film plays", |s| {
        s.width.is_some() && s.position > 0.3
    });
    p.pause().unwrap();
    wait_state(&rx, "it pauses", |s| s.paused);
    let at = p.snapshot().position;
    p.hide_video().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let s = p.snapshot();
    assert!(s.has_video && !s.idle, "it has not ended: {s:?}");
    p.show_video().unwrap();
    p.play().unwrap();
    let s = wait_state(&rx, "it plays on", |s| {
        s.width.is_some() && s.position > at + 0.3
    });
    assert!(s.position < 5.0, "from where it was: {}", s.position);
}

#[test]
fn restores_the_selected_external_subtitle_even_when_its_number_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let sub = dir.path().join("chosen.sv.srt");
    std::fs::write(&sub, "1\n00:00:00,000 --> 00:00:05,000\nHej!\n").unwrap();
    let path = sub.to_str().unwrap();
    let (p, rx) = player(dir.path());
    let key = "kinora-stream://v1/test/series/show/2/1";
    let options = LoadOptions {
        stream_url: Some(clip.display().to_string()),
        paused: true,
        start: Some(3.0),
        ..Default::default()
    };
    p.load(key, options.clone()).unwrap();
    wait_event(&rx, "loaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    p.add_subtitle(path).unwrap();
    let selected = |s: &PlaybackSnapshot| {
        s.tracks
            .iter()
            .any(|t| t.external_filename.as_deref() == Some(path) && Some(t.id) == s.subtitle_track)
    };
    let s = wait_state(&rx, "selected external track", selected);
    let choice = kinora_playback::SubtitleChoice::current(&s).unwrap();
    p.stop().unwrap();
    wait_event(&rx, "stopped", |e| matches!(e, PlayerEvent::Ended { .. }));
    // Both files have the same language and basename, but different paths.
    let alternative = dir.path().join("alternative");
    std::fs::create_dir(&alternative).unwrap();
    let other = alternative.join("chosen.sv.srt");
    std::fs::copy(&sub, &other).unwrap();
    p.load(
        key,
        LoadOptions {
            external_subtitles: vec![other.display().to_string(), path.into()],
            subtitle_choice: Some(choice),
            ..options
        },
    )
    .unwrap();
    wait_event(&rx, "reopened", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    let resumed = wait_state(&rx, "same subtitle after resume", |s| {
        selected(s) && s.position > 2.8
    });
    assert_ne!(resumed.subtitle_track, s.subtitle_track);
}

#[test]
fn resumes_at_29_minutes_with_the_same_embedded_subtitle_after_a_source_change() {
    // One small frame per second allows a real 29-minute seek without waiting
    // for the movie to play. English is marked as default in both encodes.
    let dir = tempfile::tempdir().unwrap();
    let clip = |name: &str, languages: [&str; 2]| {
        let path = dir.path().join(name);
        let mut ffmpeg = Command::new("ffmpeg");
        ffmpeg.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=64x36:rate=1:duration=1800",
        ]);
        for lang in languages {
            let sub = dir.path().join(format!("{lang}.srt"));
            std::fs::write(&sub, format!("1\n00:28:59,000 --> 00:29:15,000\n{lang}\n")).unwrap();
            ffmpeg.arg("-i").arg(sub);
        }
        ffmpeg.args([
            "-map", "0:v", "-map", "1:s", "-map", "2:s", "-c:v", "ffv1", "-g", "1", "-c:s", "srt",
        ]);
        for (i, lang) in languages.iter().enumerate() {
            ffmpeg
                .arg(format!("-metadata:s:s:{i}"))
                .arg(format!("language={lang}"));
            ffmpeg
                .arg(format!("-disposition:s:{i}"))
                .arg(if *lang == "eng" { "default" } else { "0" });
        }
        assert!(ffmpeg.arg(&path).status().unwrap().success());
        path.display().to_string()
    };
    let original = clip("original.mkv", ["eng", "swe"]);
    let replacement = clip("alternative.mkv", ["swe", "eng"]);
    let key = "kinora-stream://v1/test/series/show/2/1";
    let common = LoadOptions {
        paused: true,
        start: Some(1740.0),
        subtitle_delay: 0.25,
        audio_delay: -0.3,
        ..Default::default()
    };
    let saved = {
        let (p, rx) = player(dir.path());
        p.load(
            key,
            LoadOptions {
                stream_url: Some(original),
                ..common.clone()
            },
        )
        .unwrap();
        let opening = wait_state(&rx, "opening a resumed episode", |s| {
            s.location.as_deref() == Some(key)
        });
        assert_eq!(opening.position, 1740.0);
        wait_event(&rx, "first file", |e| {
            matches!(e, PlayerEvent::FileLoaded { .. })
        });
        p.set_subtitle_track(Some(2)).unwrap();
        let s = wait_state(&rx, "manually selected Swedish", |s| {
            s.subtitle_track == Some(2) && s.paused && (s.position - 1740.0).abs() < 0.5
        });
        let choice = kinora_playback::SubtitleChoice::current(&s).unwrap();
        serde_json::to_string(&choice).unwrap()
    };
    // A fresh player cannot inherit the previous sid from mpv.
    let (p, rx) = player(dir.path());
    p.load(
        key,
        LoadOptions {
            stream_url: Some(replacement),
            subtitle_choice: Some(serde_json::from_str(&saved).unwrap()),
            ..common.clone()
        },
    )
    .unwrap();
    let s = wait_state(&rx, "Swedish at 29:00 on the new file", |s| {
        s.paused
            && (s.position - 1740.0).abs() < 0.5
            && !s.checking_resume
            && (s.audio_delay + 0.3).abs() < 0.0005
            && s.subtitle_delay == 0.25
            && s.tracks.iter().any(|t| {
                t.kind == TrackKind::Subtitle
                    && Some(t.id) == s.subtitle_track
                    && t.language.as_deref() == Some("swe")
                    && !t.external
            })
    });
    assert_eq!(s.subtitle_track, Some(1));
    assert_eq!(s.location.as_deref(), Some(key));
    let unrelated = clip("unrelated.mkv", ["eng", "ita"]);
    p.load(
        key,
        LoadOptions {
            stream_url: Some(unrelated),
            subtitle_choice: Some(serde_json::from_str(&saved).unwrap()),
            ..common
        },
    )
    .unwrap();
    wait_event(&rx, "replacement loaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    wait_state(&rx, "no unrelated subtitle fallback", |s| {
        s.paused
            && !s.checking_resume
            && s.subtitle_track.is_none()
            && s.tracks
                .iter()
                .any(|t| t.language.as_deref() == Some("ita"))
    });
}

#[test]
fn different_cut_waits_for_confirmation_before_starting_history() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    let location = "kinora-stream://v1/demo/series/123/1/1";
    let open = |start, previous, paused, edition_changed| {
        p.load(
            location,
            LoadOptions {
                stream_url: Some(clip.display().to_string()),
                start: Some(start),
                resume_duration: Some(previous),
                edition_changed,
                paused,
                ..Default::default()
            },
        )
        .unwrap();
    };
    let review = || {
        let until = Instant::now() + PATIENCE;
        loop {
            let event = rx
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .unwrap();
            match event {
                PlayerEvent::FileLoaded { .. } => panic!("premature history"),
                PlayerEvent::Ended { reason, .. } => panic!("unexpected end: {reason:?}"),
                PlayerEvent::State(s) if s.paused && s.resume_review.is_some() => {
                    break s.resume_review.unwrap();
                }
                _ => {}
            }
        }
    };
    // The old timestamp is past the end of the shorter replacement.
    open(29., 60., false, false);
    let first = review();
    assert_eq!(first.saved, 29.);
    assert_eq!(first.suggested, 3.);
    assert!(p.resolve_resume(first.id, Some(99.)).is_err());
    p.resolve_resume(first.id, None).unwrap();
    wait_event(&rx, "cancel", |event| {
        assert!(!matches!(event, PlayerEvent::FileLoaded { .. }));
        matches!(
            event,
            PlayerEvent::Ended {
                reason: EndReason::Stopped,
                ..
            }
        )
    });
    open(2., 6., false, true);
    let second = review();
    assert!(second.edition_changed);
    assert!(p.resolve_resume(first.id, Some(3.)).is_err());
    p.resolve_resume(second.id, Some(3.5)).unwrap();
    wait_event(&rx, "accepted resume", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    wait_state(&rx, "playing from adjusted point", |s| {
        !s.paused && s.resume_review.is_none() && (3.4..4.5).contains(&s.position)
    });
    open(1., 6., false, false);
    wait_event(&rx, "same duration", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    wait_state(&rx, "automatic resume", |s| {
        !s.paused
            && !s.checking_resume
            && s.resume_review.is_none()
            && (0.9..2.).contains(&s.position)
    });
}

/// Driven by scripts/test-screen-transfer.py with the position returned by
/// the server after the Android sender has gone away.
#[test]
#[ignore = "requires two generated episodes and a live handoff"]
fn continue_on_linux() {
    use kinora_playback::{Queue, QueueEntry};
    let dir = tempfile::tempdir().unwrap();
    let mut config = PlayerConfig::headless(dir.path().to_path_buf());
    config.audio_languages = vec![std::env::var("KINORA_AUDIO").unwrap()];
    config.subtitle_languages = vec![std::env::var("KINORA_SUBTITLE").unwrap()];
    let (tx, rx) = channel();
    let p = Player::new(config, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let mut queue = Queue::default();
    let entries = ["KINORA_RESUME_FILE", "KINORA_NEXT_FILE"]
        .map(|key| QueueEntry::for_location(&std::env::var(key).unwrap()));
    let position: f64 = std::env::var("KINORA_POSITION_MS")
        .unwrap()
        .parse()
        .unwrap();
    let first = queue.replace(entries.to_vec(), 0).unwrap();
    p.load(
        &first.location,
        LoadOptions {
            start: Some(position / 1000.),
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    let correct = |s: &PlaybackSnapshot| {
        s.tracks.iter().any(|t| {
            t.kind == TrackKind::Subtitle
                && Some(t.id) == s.subtitle_track
                && t.language.as_deref() == Some("swe")
        }) && s.tracks.iter().any(|t| {
            t.kind == TrackKind::Audio
                && Some(t.id) == s.audio_track
                && t.language.as_deref() == Some("eng")
        })
    };
    let resumed = wait_state(&rx, "29:00 with English and Swedish", |s| {
        s.paused && (s.position - 1740.).abs() < 1. && correct(s)
    });
    p.play().unwrap();
    wait_state(&rx, "playback after handoff", |s| {
        s.position > 1740.3 && !s.paused
    });
    p.seek_to(resumed.duration.unwrap() - 1.5).unwrap();
    wait_event(&rx, "first episode completed", |e| {
        matches!(
            e,
            PlayerEvent::Ended {
                reason: EndReason::Eof,
                ..
            }
        )
    });
    let second = queue.advance_after_end().unwrap();
    p.load(&second.location, LoadOptions::default()).unwrap();
    wait_state(&rx, "next episode with reordered audio", |s| {
        s.location.as_ref() == Some(&second.location) && s.position > 0.3 && !s.paused && correct(s)
    });
    assert!(queue.advance_after_end().is_none());
}

#[test]
fn two_languages_live_style_and_audio_modes_do_not_restart_playback() {
    use kinora_core::settings::{AudioMode, SubtitleSettings};
    let dir = tempfile::tempdir().unwrap();
    let (clip, ext) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    p.load(
        clip.to_str().unwrap(),
        LoadOptions {
            paused: true,
            ..Default::default()
        },
    )
    .unwrap();
    wait_event(&rx, "file loaded", |e| {
        matches!(e, PlayerEvent::FileLoaded { .. })
    });
    p.add_subtitle(ext.to_str().unwrap()).unwrap();
    let state = wait_state(&rx, "Swedish and English subtitles", |s| {
        s.tracks
            .iter()
            .any(|t| t.external && Some(t.id) == s.subtitle_track)
    });
    let swedish = state.subtitle_track.unwrap();
    let english = state
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Subtitle && !t.external)
        .unwrap()
        .id;
    // The automatic sidecar and explicit sub-add can have separate IDs.
    // Select the observed one before making a second selection.
    p.set_subtitle_track(Some(swedish)).unwrap();
    assert!(p.set_secondary_subtitle_track(Some(swedish)).is_err());
    p.set_secondary_subtitle_track(Some(english)).unwrap();
    wait_state(&rx, "both languages", |s| {
        s.secondary_subtitle_track == Some(english) && s.subtitle_track == Some(swedish)
    });
    let style = SubtitleSettings {
        background_color: "#112233".into(),
        background_opacity: 80,
        position: 15,
        font: "serif".into(),
        font_scale: 1.3,
        ..Default::default()
    };
    p.set_subtitle_style(&(&style).into()).unwrap();
    p.seek_to(2.).unwrap();
    wait_state(&rx, "seek with two languages", |s| {
        s.paused && (s.position - 2.).abs() < 0.2 && s.secondary_subtitle_track == Some(english)
    });
    for mode in [AudioMode::Dialogue, AudioMode::Night, AudioMode::Original] {
        p.set_audio_mode(mode).unwrap();
    }
    p.set_subtitle_track(None).unwrap();
    let s = wait_state(&rx, "both languages off", |s| {
        s.secondary_subtitle_track.is_none() && s.subtitle_track.is_none()
    });
    assert!(s.paused && (s.position - 2.).abs() < 0.25);
    assert!(p.set_secondary_subtitle_track(Some(english)).is_err());
    p.set_subtitle_track(Some(english)).unwrap();
    let download = dir.path().join("download.sv.srt");
    std::fs::copy(&ext, &download).unwrap();
    p.add_subtitle_as(download.to_str().unwrap(), true).unwrap();
    let downloaded = wait_state(&rx, "online second language", |s| {
        s.subtitle_track == Some(english)
            && s.tracks.iter().any(|t| {
                t.external_filename.as_deref() == download.to_str()
                    && s.secondary_subtitle_track == Some(t.id)
            })
    });
    p.add_subtitle_as(download.to_str().unwrap(), true).unwrap();
    p.add_subtitle_as(ext.to_str().unwrap(), true).unwrap();
    wait_state(&rx, "reuse the sidecar", |s| {
        s.tracks.len() == downloaded.tracks.len() && s.secondary_subtitle_track == Some(swedish)
    });
    p.set_subtitle_track(Some(swedish)).unwrap();
    wait_state(&rx, "promoted language is not duplicated", |s| {
        s.secondary_subtitle_track.is_none() && s.subtitle_track == Some(swedish)
    });
    p.set_subtitle_style(&(&SubtitleSettings::default()).into())
        .unwrap();
    p.play().unwrap();
    wait_state(&rx, "playback continues", |s| s.position > 2.4 && !s.paused);
}

#[test]
fn tv_reads_real_hdr_tags_and_switches_output_without_reloading() {
    use kinora_playback::tv::{Capabilities, Transfer, Video};
    let dir = tempfile::tempdir().unwrap();
    let (p, rx) = player(dir.path());
    for (tag, transfer) in [
        ("smpte2084", Transfer::Pq),
        ("arib-std-b67", Transfer::Hlg),
        ("bt709", Transfer::Sdr),
    ] {
        let path = dir.path().join(format!("{tag}.mkv"));
        assert!(Command::new("ffmpeg").args([
            "-v", "error", "-f", "lavfi", "-i", &format!("testsrc2=size=128x72:rate=24000/1001:duration=5,format=yuv420p10le,setparams=color_primaries=bt2020:color_trc={tag}:colorspace=bt2020nc"),
            "-f", "lavfi", "-i", "sine=frequency=440:duration=5", "-c:v", "ffv1",
            "-c:a", "pcm_s16le",
        ]).arg(&path).status().unwrap().success());
        p.load(
            path.to_str().unwrap(),
            LoadOptions {
                paused: true,
                ..Default::default()
            },
        )
        .unwrap();
        wait_event(&rx, "file loaded", |e| {
            matches!(e, PlayerEvent::FileLoaded { .. })
        });
        let state = wait_state(&rx, "video transfer and frame rate", |s| {
            s.paused
                && s.has_video
                && s.container_fps.is_some()
                && s.transfer.is_some()
                && Video::from(s).transfer == transfer
        });
        assert!((state.container_fps.unwrap() - 23.976).abs() < 0.01);
        let caps = Capabilities {
            channels: 6,
            pq: true,
            hlg: true,
            nits: 750,
            ten_bit: true,
        };
        p.set_tv_target(caps.target(Video::from(&state))).unwrap();
        p.set_tv_audio(caps).unwrap();
        p.seek_to(2.).unwrap();
        wait_state(&rx, "paused seek", |s| {
            s.paused && (s.position - 2.).abs() < 0.1
        });
        p.set_tv_target(Default::default()).unwrap();
        p.set_tv_audio(Default::default()).unwrap();
        p.play().unwrap();
        let state = wait_state(&rx, "resumed", |s| !s.paused && s.position > 2.1);
        assert_eq!(Video::from(&state).millihertz, 23976);
        assert!(state.position < 3.5);
    }
}

#[test]
fn same_runtime_with_a_different_chapter_layout_waits_without_starting_history() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let (p, rx) = player(dir.path());
    p.load(
        "kinora-stream://v1/demo/movie/film",
        LoadOptions {
            stream_url: Some(clip.display().to_string()),
            start: Some(2.),
            resume_duration: Some(6.),
            resume_chapters: vec![0., 2., 4.],
            ..Default::default()
        },
    )
    .unwrap();
    let s = wait_state(&rx, "chapter review", |s| {
        s.paused && s.resume_review.is_some()
    });
    let r = s.resume_review.unwrap();
    assert!(r.chapters_changed && !r.edition_changed);
    p.resolve_resume(r.id, None).unwrap();
    wait_event(&rx, "cancel chapter review", |event| {
        assert!(!matches!(event, PlayerEvent::FileLoaded { .. }));
        matches!(
            event,
            PlayerEvent::Ended {
                reason: EndReason::Stopped,
                ..
            }
        )
    });
}

/// Both decoders are real libmpv instances. Exercise the pause/seek/play
/// sequence independently of the simulated platform clients in the HTTP test.
#[test]
fn transfer_between_two_paused_start_players() {
    let dir = tempfile::tempdir().unwrap();
    let (clip, _) = fixture(dir.path());
    let loc = clip.to_str().unwrap();
    let devices = [player(dir.path()), player(dir.path())];
    for i in 0..40 {
        let (origin, a) = &devices[i % 2];
        let (target, b) = &devices[1 - i % 2];
        let start = 1. + (i % 5) as f64 * 0.4;
        origin
            .load(
                loc,
                LoadOptions {
                    start: Some(start),
                    ..Default::default()
                },
            )
            .unwrap();
        wait_event(a, "origin loaded", |e| {
            matches!(e, PlayerEvent::FileLoaded { .. })
        });
        wait_state(a, "playing", |s| {
            !s.idle && !s.paused && s.position >= start
        });
        target
            .load(
                loc,
                LoadOptions {
                    start: Some(0.5),
                    paused: true,
                    audio_track: Some(Some(2)),
                    subtitle_track: Some(Some(1)),
                    ..Default::default()
                },
            )
            .unwrap();
        wait_event(b, "target loaded", |e| {
            matches!(e, PlayerEvent::FileLoaded { .. })
        });
        wait_state(b, "silent preview", |s| {
            s.paused
                && s.audio_track == Some(2)
                && s.subtitle_track == Some(1)
                && (s.position - 0.5).abs() < 0.1
        });
        origin.pause().unwrap();
        let final_state = wait_state(a, "origin stopped advancing", |s| {
            s.paused && !s.idle && s.position >= start
        });
        target.seek_to(final_state.position).unwrap();
        let aligned = wait_state(b, "aligned", |s| {
            s.paused && (s.position - final_state.position).abs() < 0.25
        });
        assert_eq!(aligned.audio_track, Some(2));
        assert_eq!(aligned.subtitle_track, Some(1));
        assert!(origin.snapshot().paused);
        target.play().unwrap();
        let started = wait_state(b, "receiver playing", |s| !s.idle && !s.paused);
        assert!((started.position - final_state.position).abs() <= 1.);
        assert!(origin.snapshot().paused);
        for (p, rx) in &devices {
            p.stop().unwrap();
            wait_event(rx, "stopped", |e| matches!(e, PlayerEvent::Ended { .. }));
            wait_state(rx, "idle", |s| s.idle);
        }
    }
}
