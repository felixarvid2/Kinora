//! The player's proxy to a Kinora server adds the token itself and never
//! lets it, or the player, go anywhere else.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kinora_network::{ServerClient, ServerProxy};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Read one request head from `sock`.
async fn head(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut b = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut b).await.unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&b[..n]);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

async fn get(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
    s.write_all(
        format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes=0-\r\n\r\n").as_bytes(),
    )
    .await
    .unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn the_token_stays_with_its_server() {
    // Another host, which must never be contacted.
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let elsewhere_addr = elsewhere.local_addr().unwrap();
    let contacted = Arc::new(AtomicUsize::new(0));
    {
        let contacted = contacted.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = elsewhere.accept().await {
                contacted.fetch_add(1, Ordering::SeqCst);
                let _ = s
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .await;
            }
        });
    }
    // The server: item 1 redirects elsewhere, item 2 is a playlist naming
    // the other host, HLS files are served; every request must carry the
    // token.
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    {
        let seen = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                let h = head(&mut s).await;
                let path = h.split(' ').nth(1).unwrap_or("").to_string();
                assert!(
                    h.contains("authorization: Bearer secret-token")
                        || h.contains("Authorization: Bearer secret-token"),
                    "{h}"
                );
                seen.lock().unwrap().push(path.clone());
                let answer = match path.as_str() {
                    "/api/items/1/stream" => format!(
                        "HTTP/1.1 302 Found\r\nLocation: http://{elsewhere_addr}/steal\r\nContent-Length: 0\r\n\r\n"
                    ),
                    "/api/items/2/stream" => {
                        let body = format!("#EXTM3U\nhttp://{elsewhere_addr}/steal\n");
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    "/api/transcode/abc123/index.m3u8" => {
                        let body = "#EXTM3U\n#EXTINF:4,\nseg00000.ts\n";
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    }
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
                };
                let _ = s.write_all(answer.as_bytes()).await;
            }
        });
    }

    let proxy = ServerProxy::start(ServerClient::new()).await.unwrap();
    proxy.register(7, &base, "secret-token");

    // A redirect is not followed and not passed on to the player.
    let redirected = get(&proxy.item_url(7, 1)).await;
    assert!(redirected.starts_with("HTTP/1.1 502"), "{redirected}");
    assert!(!redirected.contains("steal"), "{redirected}");

    // A playlist reaches the player as data; fetching what it names is
    // then the player's business, without any token.
    let playlist = get(&proxy.item_url(7, 2)).await;
    assert!(playlist.starts_with("HTTP/1.1 200"), "{playlist}");
    assert!(!playlist.contains("secret-token"), "{playlist}");

    let hls = get(&proxy.hls_url(7, "abc123")).await;
    assert!(hls.contains("application/vnd.apple.mpegurl"), "{hls}");
    assert!(hls.ends_with("seg00000.ts\n"), "{hls}");

    // Wrong secret, unknown server, other paths: refused without asking
    // the server.
    let good = proxy.item_url(7, 2);
    let mut parts: Vec<&str> = good.split('/').collect();
    let forged = "0".repeat(parts[3].len());
    parts[3] = &forged;
    let wrong = parts.join("/");
    for url in [
        wrong,
        proxy.item_url(8, 2),
        proxy.item_url(7, 2).replace("/items/2", "/users"),
    ] {
        let r = get(&url).await;
        assert!(r.starts_with("HTTP/1.1 404"), "{url}: {r}");
    }
    proxy.forget(7);
    assert!(get(&proxy.item_url(7, 2)).await.starts_with("HTTP/1.1 404"));

    assert_eq!(
        contacted.load(Ordering::SeqCst),
        0,
        "the other host was contacted"
    );
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "/api/items/1/stream",
            "/api/items/2/stream",
            "/api/transcode/abc123/index.m3u8"
        ]
    );
}
