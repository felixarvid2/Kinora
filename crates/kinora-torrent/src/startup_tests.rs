use super::*;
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
            let data = metadata(count);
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

async fn first_byte(url: &str) {
    let (addr, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let mut client = TcpStream::connect(addr).await.unwrap();
    client
        .write_all(
            format!("GET /{path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=0-0\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let mut data = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), client.read_to_end(&mut data))
        .await
        .unwrap()
        .unwrap();
    assert!(data.starts_with(b"HTTP/1.1 206") && data.ends_with(b"\r\n\r\n\0"));
}

#[tokio::test]
async fn inspect_then_play() {
    let dir = tempfile::tempdir().unwrap();
    let service = TorrentService::new(dir.path().into());
    std::fs::write(dir.path().join("test.mp4"), vec![0; 65536]).unwrap();
    let (request, calls) = fixture(1).await;
    assert_eq!(service.inspect(&request).await.unwrap(), "test.mp4");
    let start = Instant::now();
    first_byte(&service.open(&request).await.unwrap().url).await;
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
    let seed = Session::new_with_opts(
        seed_dir.path().into(),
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
            AddTorrent::from_bytes(data.clone()),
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
        .set(Arc::new(listed))
        .ok()
        .unwrap();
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
    let opened = service.open(&request).await.unwrap();
    assert!(!handle.is_paused());
    assert_eq!(handle.only_files(), Some(vec![0]));
    first_byte(&opened.url).await;
    // Playback must still fetch pieces beyond the speculative buffer.
    tokio::time::timeout(Duration::from_secs(8), async {
        let mut reader = handle.clone().stream(0).await.unwrap();
        reader
            .seek(std::io::SeekFrom::Start(48 * 1024 * 1024))
            .await
            .unwrap();
        assert_eq!(reader.read_u8().await.unwrap(), 0);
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
