//! Against a real SMB server. Skipped (with a message) unless
//! KINORA_TEST_SMB, KINORA_TEST_SMB_USER and KINORA_TEST_SMB_PASSWORD are
//! set; `scripts/samba-test-server.sh` starts a suitable Samba server with
//! a share holding a `Movies/Harbour Lights (2019)/…mkv` file.

use std::sync::Arc;

use kinora_network::proxy::StreamProxy;
use kinora_network::{NetworkError, SmbLocation, SmbPool, SmbSource};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn source() -> Option<SmbSource> {
    let uri = std::env::var("KINORA_TEST_SMB").ok()?;
    Some(SmbSource {
        location: SmbLocation::parse(&uri).unwrap(),
        username: std::env::var("KINORA_TEST_SMB_USER").ok()?,
        password: std::env::var("KINORA_TEST_SMB_PASSWORD").ok()?,
    })
}

macro_rules! need_server {
    () => {
        match source() {
            Some(s) => s,
            None => {
                eprintln!("skipped: KINORA_TEST_SMB is not set (see scripts/samba-test-server.sh)");
                return;
            }
        }
    };
}

const MOVIE: &str = "Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv";

async fn get(port: u16, path: &str, range: Option<&str>) -> (String, Vec<u8>) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n{range}\r\n").as_bytes())
        .await
        .unwrap();
    let mut all = Vec::new();
    s.read_to_end(&mut all).await.unwrap();
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8_lossy(&all[..split]).into_owned(),
        all[split + 4..].to_vec(),
    )
}

#[tokio::test]
async fn lists_reads_and_refuses_wrong_passwords() {
    let src = need_server!();
    assert!(SmbPool::test(&src).await.unwrap() >= 2);
    let wrong = SmbSource {
        password: "nope".into(),
        ..src.clone()
    };
    assert!(matches!(
        SmbPool::test(&wrong).await,
        Err(NetworkError::AuthFailed)
    ));
    let elsewhere = SmbSource {
        location: src.location.join("No such folder").unwrap(),
        ..src.clone()
    };
    assert!(matches!(
        SmbPool::test(&elsewhere).await,
        Err(NetworkError::NotFound(_))
    ));

    let pool = SmbPool::new();
    pool.register(1, src.clone());
    let root = pool.list(1, "").await.unwrap();
    let names: Vec<&str> = root.iter().map(|e| e.name.as_str()).collect();
    assert!(
        names.contains(&"Movies") && root.iter().all(|e| e.name != "."),
        "{names:?}"
    );
    let files = pool.list(1, "Movies/Harbour Lights (2019)").await.unwrap();
    let mkv = files
        .iter()
        .find(|e| e.name.ends_with("(2019).mkv"))
        .unwrap();
    assert!(!mkv.is_dir && mkv.size > 1000 && mkv.modified.is_some());
    assert!(pool.list(1, "../etc").await.is_err());

    let reader = pool.reader(1, MOVIE).await.unwrap();
    assert_eq!(
        reader.read_at(0, 4).await.unwrap(),
        [0x1a, 0x45, 0xdf, 0xa3],
        "Matroska header"
    );
}

#[tokio::test]
async fn the_proxy_serves_ranges_only_with_its_token() {
    let src = need_server!();
    let pool = Arc::new(SmbPool::new());
    pool.register(7, src);
    let proxy = StreamProxy::start(kinora_network::Pools {
        smb: pool.clone(),
        dav: std::sync::Arc::new(kinora_network::DavPool::new()),
    })
    .await
    .unwrap();
    let url = proxy.url(7, MOVIE);
    assert!(proxy.owns(&url));
    let path = url.splitn(4, '/').nth(3).map(|p| format!("/{p}")).unwrap();

    let (head, body) = get(proxy.port(), &path, Some("bytes=0-3")).await;
    assert!(head.starts_with("HTTP/1.1 206"), "{head}");
    assert!(head.contains("Content-Range: bytes 0-3/"), "{head}");
    assert_eq!(body, [0x1a, 0x45, 0xdf, 0xa3]);

    let (head, body) = get(proxy.port(), &path, None).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let size: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(body.len(), size, "the whole file streamed");

    let (head, _) = get(proxy.port(), &path, Some(&format!("bytes={size}-"))).await;
    assert!(head.starts_with("HTTP/1.1 416"), "{head}");
    let forged = path.replacen(&path[1..33], &"0".repeat(32), 1);
    let (head, _) = get(proxy.port(), &forged, None).await;
    assert!(head.starts_with("HTTP/1.1 404"), "wrong token: {head}");
    let (head, _) = get(proxy.port(), &path.replace("Harbour", "Nothing"), None).await;
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");

    // ffprobe reads the file through the proxy, as the scanner will.
    if let Ok(out) = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=format_name,duration",
            "-of",
            "csv=p=0",
            &url,
        ])
        .output()
        .await
    {
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("matroska"),
            "{text} {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
