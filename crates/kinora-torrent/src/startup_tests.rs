use super::*;
include!("../../../scripts/measure-frame.rs");
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

// Each piece is 64 KiB of zeroes. No external trackers, DHT or media.
fn metadata(count: usize) -> Vec<u8> {
    let mut bytes = format!(
        "d4:infod6:lengthi{}e4:name8:test.mp412:piece lengthi65536e6:pieces{}:",
        count * 65536,
        count * 20
    )
    .into_bytes();
    for _ in 0..count {
        bytes.extend([
            26, 220, 149, 190, 190, 158, 234, 140, 17, 45, 64, 205, 4, 171, 122, 141, 117, 196,
            249, 97,
        ]);
    }
    bytes.extend(b"ee");
    bytes
}

async fn fixture(count: usize) -> (TorrentRequest, Arc<AtomicUsize>) {
    fixture_with_data(metadata(count)).await
}

async fn fixture_with_data(data: Vec<u8>) -> (TorrentRequest, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = format!("http://{}/fixture.torrent", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = requests.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let mut buf = [0; 2048];
            if client.read(&mut buf).await.unwrap() == 0 {
                continue;
            }
            calls.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_millis(200)).await;

            client.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/x-bittorrent\r\nContent-Length: {}\r\n\r\n",data.len()).as_bytes()).await.unwrap();
            client.write_all(&data).await.unwrap();
        }
    });
    (
        TorrentRequest {
            source,
            filename: None,
            season: None,
            episode: None,
        },
        requests,
    )
}

async fn range_byte(url: &str, position: u64) {
    let (addr, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let mut client = TcpStream::connect(addr).await.unwrap();
    client
        .write_all(
            format!(
                "GET /{path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes={position}-{position}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut data = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), client.read_to_end(&mut data))
        .await
        .unwrap_or_else(|_| {
            panic!(
                "timed out reading byte {position}, received {} bytes",
                data.len()
            )
        })
        .unwrap();
    assert!(data.starts_with(b"HTTP/1.1 206") && data.ends_with(b"\r\n\r\n\0"));
}

#[tokio::test]
async fn replay_uses_managed_torrent_and_keeps_seekable_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let count = 1024;
    std::fs::File::create(dir.path().join("test.mp4"))
        .unwrap()
        .set_len(count as u64 * 65536)
        .unwrap();
    let (mut request, calls) = fixture(count).await;
    let first = service.open(&request).await.unwrap();
    let inner = service.inner().await.unwrap();
    let handle = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    handle.wait_until_initialized().await.unwrap();
    service.set_cast_offloaded(&first.url, true).await;
    assert_eq!(handle.only_files(), Some(vec![]));
    service.set_cast_offloaded(&first.url, false).await;
    assert_eq!(handle.only_files(), Some(vec![0]));
    request.source = first.info_hash.unwrap();
    request.filename = Some(first.filename);
    let mut samples = Vec::new();
    for _ in 0..11 {
        let start = Instant::now();
        let opened = service
            .open_at(&request, Some((1_740_000, 3_600_000)))
            .await
            .unwrap();
        range_byte(&opened.url, opened.size * 29 / 60).await;
        samples.push(start.elapsed());
    }
    samples.sort();
    eprintln!("Median replay to first byte: {:?}", samples[5]);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(inner.session.with_torrents(|items| items.count() == 1));
    inner.session.stop().await;
}

#[tokio::test]
async fn inspect_then_play() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    std::fs::write(dir.path().join("test.mp4"), vec![0; 65536]).unwrap();
    let (request, calls) = fixture(1).await;
    assert_eq!(service.inspect(&request).await.unwrap(), "test.mp4");
    let start = Instant::now();
    range_byte(&service.open(&request).await.unwrap().url, 0).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    eprintln!(
        "Play to first byte: {:?}, {} metadata requests",
        start.elapsed(),
        calls.load(Ordering::Relaxed)
    );
    service
        .inner()
        .await
        .unwrap()
        .session
        .cancellation_token()
        .cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn preload_fetches_from_local_seed_without_opening_player() {
    // Serve a generated file over loopback. The existing video has the
    // same name but belongs to an unrelated torrent.
    let seed_dir = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let unrelated = dir.path().join("test.mp4");
    std::fs::write(&unrelated, b"current episode").unwrap();
    let count = 1024;
    let data = metadata(count);
    std::fs::File::create(seed_dir.path().join("test.mp4"))
        .unwrap()
        .set_len(count as u64 * 65536)
        .unwrap();
    let seed = local_seed(seed_dir.path(), &data).await;
    // Hand the same verified public metadata to a second, isolated
    // session. Only this test injects a peer, never the network protocol.
    let sender = TorrentService::new(seed_dir.path().to_owned());
    let (source, _) = fixture(count).await;
    let playing = sender.open(&source).await.unwrap();
    assert!(
        sender
            .cast_source(&(playing.url.clone() + "-fake"))
            .await
            .is_none()
    );
    // A cold Cast may receive a header probe before or after the seek.
    // Use fresh sessions to ensure neither order relies on cached pieces.
    let resume_byte = playing.size * 29 / 60;
    let cache = dir.path().join("cache/transcode/torrent");
    for ranges in [[resume_byte, 0], [0, resume_byte]] {
        let selection = sender.cast_source(&playing.url).await.unwrap();
        let cast = selection
            .open_inner(&cache, Some((1740000, 3600000)), seed.listen_addr())
            .await
            .unwrap();
        assert!(std::fs::read_dir(&cache).unwrap().any(|entry| {
            let path = entry.unwrap().path();
            path.is_dir()
                && path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("kinora-cast-")
        }));
        for position in ranges {
            range_byte(cast.url(), position).await;
        }
    }
    sender.retire(&playing.url).await;

    let service = TorrentService::new(dir.path().into());
    let inner = service.inner().await.unwrap();
    let AddTorrentResponse::ListOnly(mut listed) = inner
        .session
        .add_torrent(
            AddTorrent::from_bytes(data),
            Some(AddTorrentOptions {
                list_only: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap()
    else {
        panic!()
    };
    listed.seen_peers.push(seed.listen_addr().unwrap());
    let request = TorrentRequest {
        source: listed.info_hash.as_string(),
        filename: None,
        season: None,
        episode: None,
    };
    service
        .startup
        .listing(&request.source)
        .set(startup::Metadata::new(listed))
        .ok()
        .unwrap();
    let (_cancel, rx) = tokio::sync::oneshot::channel();
    service
        .preload_with_limit(&request, rx, Some(2))
        .await
        .unwrap();
    let mobile = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    assert!(mobile.is_paused());
    let saved = mobile.stats().file_progress[0];
    assert!(
        saved > 0 && saved <= 2 * 1024 * 1024,
        "metered bytes: {saved}"
    );
    let (_cancel, rx) = tokio::sync::oneshot::channel();
    service.preload(&request, rx).await.unwrap();
    assert!(inner.entries.lock().unwrap().is_empty());
    let handle = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    assert!(handle.is_paused());
    let progress = handle.stats().file_progress[0];
    eprintln!(
        "Verified {} bytes of {} before Play",
        progress,
        count * 65536
    );
    assert!((2097152..(count as u64 * 65536)).contains(&progress));
    let opened = service
        .open_at(&request, Some((1_740_000, 3_600_000)))
        .await
        .unwrap();
    assert!(!handle.is_paused());
    assert_eq!(handle.only_files(), Some(vec![0]));
    range_byte(&opened.url, 0).await;
    // The true range may be well beyond the bitrate estimate. Use the
    // loopback server just like mpv, and check that it drops the hint.
    range_byte(&opened.url, 48 * 1024 * 1024 + 17).await;
    let task = inner
        .entries
        .lock()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .prime
        .clone();
    tokio::time::timeout(Duration::from_secs(1), async {
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(std::fs::read(unrelated).unwrap(), b"current episode");
    tokio::join!(inner.session.stop(), seed.stop());
}

#[tokio::test]
async fn foreground_takes_over_an_unfinished_read_and_cancellation_does_not_pause_it() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let inner = service.inner().await.unwrap();
    let (request, calls) = fixture(2).await;
    let (cancel, rx) = tokio::sync::oneshot::channel();
    // With no peers the read stays pending until cancelled.
    let warm = service.preload(&request, rx);
    let play = async {
        while inner.session.with_torrents(|items| items.next().is_none()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _opened = service.open(&request).await.unwrap();
        cancel.send(()).unwrap();
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let (result, ()) = tokio::join!(warm, play);
        result.unwrap();
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let handle = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    assert!(!handle.is_paused());
    assert_eq!(handle.only_files(), Some(vec![0]));
    inner.session.stop().await;
}

#[test]
fn resume_hint_aims_before_29_minutes_and_rejects_bad_times() {
    let size = 3600 * 1024 * 1024;
    assert_eq!(
        resume::estimate(size, Some((1_740_000, 3_600_000))),
        Some(1739 * 1024 * 1024)
    );
    for hint in [
        None,
        Some((1, 0)),
        Some((-1, 60)),
        Some((60, 60)),
        Some((61, 60)),
        Some((1, 3600)),
    ] {
        assert_eq!(resume::estimate(size, hint), None);
    }
    assert!(resume::estimate(u64::MAX, Some((i64::MAX - 1, i64::MAX))).is_some());
}

#[tokio::test]
async fn cached_resume_checks_the_whole_piece_across_episode_boundaries() {
    use librqbit_sha1_wrapper::{ISha1, Sha1};
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let inner = service.inner().await.unwrap();
    let mut bytes = b"d4:infod5:filesld6:lengthi32768e4:pathl5:a.mp4eed6:lengthi32768e4:pathl5:b.mp4eee4:name4:show12:piece lengthi65536e6:pieces20:".to_vec();
    let mut hash = Sha1::new();
    hash.update(&vec![1; 32768]);
    hash.update(&vec![2; 32768]);
    bytes.extend(hash.finish());
    bytes.extend(b"ee");
    let AddTorrentResponse::Added(_, handle) = inner
        .session
        .add_torrent(
            AddTorrent::from_bytes(bytes),
            Some(AddTorrentOptions {
                paused: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap()
    else {
        panic!()
    };
    handle.wait_until_initialized().await.unwrap();
    let meta = handle.with_metadata(Arc::clone).unwrap();
    // Use a separate fixture directory so the running service cannot repair it.
    let cache = tempfile::tempdir().unwrap();
    let first = cache.path().join(&meta.file_infos[0].relative_filename);
    let second = cache.path().join(&meta.file_infos[1].relative_filename);
    std::fs::create_dir_all(first.parent().unwrap()).unwrap();
    std::fs::write(&second, vec![2; 32768]).unwrap();
    let read = || resume::read_piece(&meta, cache.path(), 1, 17);
    assert!(read().is_none());
    std::fs::write(&first, vec![1; 32768]).unwrap();
    let (piece, skip) = read().unwrap();
    assert_eq!(skip, 32768 + 17);
    assert_eq!(&piece[skip..], vec![2; 32768 - 17]);
    assert!(resume::read_piece(&meta, cache.path(), 1, 32768).is_none());
    std::fs::write(&first, vec![3; 32768]).unwrap();
    assert!(read().is_none());
    std::fs::write(&first, vec![1; 32767]).unwrap();
    assert!(read().is_none());
    inner.session.stop().await;
}

#[test]
fn season_pack_shares_metadata_but_not_selection_or_trackers() {
    let source = format!(
        "magnet:?xt=urn:btih:{}&tr=https%3A%2F%2Ftracker.example",
        "1".repeat(40)
    );
    let episode = |index| TorrentRequest {
        source: format!("{source}&so={index}"),
        filename: None,
        season: None,
        episode: None,
    };
    let files = vec![
        (0, "One.mkv".to_owned(), 80_000),
        (1, "Two.mkv".to_owned(), 90_000),
    ];
    let startup = startup::Startup::default();
    let listing = |s: &str| startup.listing(&startup::metadata_source(s));
    assert!(Arc::ptr_eq(
        &listing(&episode(0).source),
        &listing(&episode(1).source)
    ));
    assert!(Arc::ptr_eq(
        &listing(&format!("magnet:?so=2&{}", &source[8..])),
        &listing(&source)
    ));
    assert!(!Arc::ptr_eq(
        &listing(&source),
        &listing(&source.replace("tracker", "other"))
    ));
    assert!(!Arc::ptr_eq(
        &listing("https://example.org/a?so=0"),
        &listing("https://example.org/a?so=1")
    ));
    for i in [0, 1] {
        assert_eq!(select_video(&files, &episode(i)).unwrap().0, i);
    }
    assert!(select_video(&files, &episode(2)).is_none());
}

#[tokio::test]
async fn metadata_load_does_not_wait_for_saved_position() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let (request, calls) = fixture(1).await;
    let progress = async {
        while calls.load(Ordering::Relaxed) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Some((1_740_000, 3_600_000))
    };
    tokio::time::timeout(
        Duration::from_secs(5),
        service.open_with_progress(&request, progress),
    )
    .await
    .unwrap()
    .unwrap();
    service.inner().await.unwrap().session.stop().await;
}

#[tokio::test]
async fn retiring_a_source_keeps_new_readers_and_reuses_verified_data() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let (request, calls) = fixture(1).await;
    std::fs::write(dir.path().join("test.mp4"), vec![0; 65536]).unwrap();
    let first = service.open(&request).await.unwrap();
    let inner = service.inner().await.unwrap();
    let handle = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    handle.wait_until_initialized().await.unwrap();
    let next = service.open(&request).await.unwrap();
    service.retire(&format!("{}x", first.url)).await;
    assert_eq!(inner.entries.lock().unwrap().len(), 2);
    service.retire(&first.url).await;
    service.retire(&first.url).await;
    assert!(!handle.is_paused());
    assert_eq!(inner.entries.lock().unwrap().len(), 1);
    range_byte(&next.url, 12345).await;
    service.retire(&next.url).await;
    assert!(handle.is_paused());
    assert!(inner.entries.lock().unwrap().is_empty());
    assert_eq!(handle.only_files(), Some(vec![]));
    let resumed = service.open(&request).await.unwrap();
    assert!(!handle.is_paused());
    assert_eq!(handle.only_files(), Some(vec![0]));
    range_byte(&resumed.url, 12345).await;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    // The promotion lock orders a simultaneous close and re-open.
    let (_, new) = tokio::join!(service.retire(&resumed.url), service.open(&request));
    range_byte(&new.unwrap().url, 23456).await;
    assert!(!handle.is_paused());
    inner.session.stop().await;
}

#[tokio::test]
async fn inactive_download_is_paused_without_affecting_the_next_torrent() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let (one, _) = fixture(11).await;
    let (two, _) = fixture(16).await;
    let first = service.open(&one).await.unwrap();
    let inner = service.inner().await.unwrap();
    let handle = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    handle.wait_until_initialized().await.unwrap();
    assert!(!handle.stats().finished);
    let next = service.open(&two).await.unwrap();
    assert_ne!(first.info_hash, next.info_hash);
    service.retire(&first.url).await;
    assert!(handle.is_paused());
    let current = inner
        .entries
        .lock()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .torrent
        .clone();
    current.wait_until_initialized().await.unwrap();
    assert!(!current.is_paused());
    service.retire(&next.url).await;
    inner.session.stop().await;
}

async fn local_seed(path: &std::path::Path, data: &[u8]) -> Arc<Session> {
    let seed = Session::new_with_opts(
        path.into(),
        SessionOptions {
            listen: Some(librqbit::ListenerOptions {
                listen_addr: "127.0.0.1:0".parse().unwrap(),
                ..Default::default()
            }),
            ..TorrentService::session_options()
        },
    )
    .await
    .unwrap();
    let AddTorrentResponse::Added(_, handle) = seed
        .add_torrent(
            AddTorrent::from_bytes(data.to_vec()),
            Some(AddTorrentOptions {
                overwrite: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap()
    else {
        panic!()
    };
    handle.wait_until_initialized().await.unwrap();
    assert!(handle.stats().finished);

    seed
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "uses the generated KINORA_CAST_CLOCK and FFmpeg"]
async fn one_peer_episode() {
    use librqbit_sha1_wrapper::{ISha1, Sha1};
    use std::io::Read;
    let path = std::env::var("KINORA_CAST_CLOCK").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.mkv");
    if std::fs::hard_link(&path, &file).is_err() {
        std::fs::copy(&path, &file).unwrap();
    }
    let mut input = std::fs::File::open(&file).unwrap();
    let len = input.metadata().unwrap().len();
    let mut data = format!(
        "d4:infod6:lengthi{len}e4:name8:test.mkv12:piece lengthi262144e6:pieces{}:",
        len.div_ceil(262144) * 20,
    )
    .into_bytes();
    let mut piece = vec![0; 262144];
    for start in (0..len).step_by(piece.len()) {
        let n = (len - start).min(piece.len() as u64) as usize;
        input.read_exact(&mut piece[..n]).unwrap();
        let mut hash = Sha1::new();
        hash.update(&piece[..n]);
        data.extend(hash.finish());
    }
    data.extend(b"ee");
    let seed = local_seed(dir.path(), &data).await;
    if std::env::var_os("KINORA_MEASURE_FRAMES").is_some() {
        let mut times = vec![];
        for _ in 0..20 {
            let client = tempfile::tempdir().unwrap();
            let sender = TorrentService::new(client.path().into());
            let (source, _) = fixture_with_data(data.clone()).await;
            let start = Instant::now();
            let playing = sender.open(&source).await.unwrap();
            let selection = sender.cast_source(&playing.url).await.unwrap();
            let stream = selection
                .open_inner(
                    &client.path().join("cache/transcode/torrent"),
                    None,
                    seed.listen_addr(),
                )
                .await
                .unwrap();
            measure_frame(stream.url(), false).await;
            times.push(start.elapsed().as_millis());
        }
        report_frames("torrent", times, 8000);
    }
    let sender = TorrentService::new(dir.path().into());
    let (source, _) = fixture_with_data(data).await;
    let playing = sender.open(&source).await.unwrap();
    let selection = sender.cast_source(&playing.url).await.unwrap();
    let cast = selection
        .open_inner(
            &dir.path().join("cache/transcode/torrent"),
            Some((1740000, 3660000)),
            seed.listen_addr(),
        )
        .await
        .unwrap();
    let url = cast.url().to_owned();
    tokio::task::spawn_blocking(move || {
        // A separate video probe avoids scanning the rest of the
        // episode looking for another sparse subtitle after a short seek.
        let frame = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-rw_timeout",
                "15000000",
                "-ss",
                "1740",
                "-i",
                &url,
                "-map",
                "0:v",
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
            .unwrap();
        assert!(
            frame.status.success()
                && frame.stdout.len() == 256
                && frame.stdout.iter().all(|v| *v >= 243)
        );
        let duration = "3600";
        let output = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-rw_timeout",
                "15000000",
                "-i",
                &url,
                "-t",
                duration,
                "-map",
                "0:v",
                "-map",
                "0:4",
                "-c",
                "copy",
                "-progress",
                "pipe:1",
                "-f",
                "null",
                "-",
                "-t",
                duration,
                "-map",
                "0:2",
                "-f",
                "webvtt",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let out = String::from_utf8(output.stdout).unwrap();
        assert!(out.contains("Svenska 29:00"));
        let timestamp = out
            .lines()
            .filter_map(|line| line.strip_prefix("out_time_us=")?.parse::<i64>().ok())
            .max()
            .unwrap();
        assert!(timestamp >= duration.parse::<i64>().unwrap() * 1000000 - 100000);
    })
    .await
    .unwrap();
    sender.retire(&playing.url).await;
    seed.cancellation_token().cancel();
}

#[tokio::test]
async fn switching_at_29_minutes_releases_a_missing_piece() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let (source, _) = fixture(1024).await;
    let opened = service
        .open_at(&source, Some((1740000, 3600000)))
        .await
        .unwrap();
    let (addr, path) = opened
        .url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let mut socket = TcpStream::connect(addr).await.unwrap();
    let at = opened.size * 29 / 60;
    socket
        .write_all(
            format!("GET /{path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes={at}-{at}\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut data = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !data.ends_with(b"\r\n\r\n") {
            data.push(socket.read_u8().await.unwrap());
        }
    })
    .await
    .unwrap();
    assert!(data.starts_with(b"HTTP/1.1 206"));
    assert!(
        tokio::time::timeout(Duration::from_millis(100), socket.read_u8())
            .await
            .is_err()
    );
    tokio::time::timeout(Duration::from_secs(1), async {
        service.retire(&opened.url).await;
        assert_eq!(socket.read_to_end(&mut data).await.unwrap(), 0);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn readiness_checks_the_resume_window_and_forgets_retired_urls() {
    use std::io::{Seek, Write};
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    let size = 16 * 1024 * 1024;
    let mut file = std::fs::File::create(dir.path().join("test.mp4")).unwrap();
    file.set_len(size).unwrap();
    file.seek(std::io::SeekFrom::Start(size / 2)).unwrap();
    file.write_all(&[1]).unwrap(); // Just the scene piece fails verification.
    drop(file);
    let (request, calls) = fixture(256).await;
    let stream = service
        .open_at(&request, Some((1_740_000, 3_480_000)))
        .await
        .unwrap();
    let inner = service.inner().await.unwrap();
    let handle = inner
        .session
        .with_torrents(|items| items.next().unwrap().1.clone());
    handle.wait_until_initialized().await.unwrap();
    let status = service.readiness(&stream.url).await.unwrap();
    assert_eq!((status.ready, status.total, status.seconds), (31, 32, None));
    service.retire(&stream.url).await;
    assert!(service.readiness(&stream.url).await.is_none());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    inner.session.stop().await;
}
