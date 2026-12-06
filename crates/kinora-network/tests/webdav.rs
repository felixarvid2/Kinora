//! Against a real WebDAV server. Skipped (with a message) unless
//! KINORA_TEST_DAV, KINORA_TEST_DAV_USER and KINORA_TEST_DAV_PASSWORD are
//! set; `scripts/webdav-test-server.sh` starts WsgiDAV with a folder that
//! holds a `Movies/Harbour Lights (2019)/…mkv` file and a `poster.jpg`.

use std::sync::Arc;

use kinora_core::remote::RemoteFs;
use kinora_network::{
    DavLocation, DavPool, DavSource, NetworkError, NetworkFs, Pools, SmbPool, StreamProxy,
};

fn source() -> Option<DavSource> {
    let uri = std::env::var("KINORA_TEST_DAV").ok()?;
    Some(DavSource {
        location: DavLocation::parse(&uri).unwrap(),
        username: std::env::var("KINORA_TEST_DAV_USER").ok()?,
        password: std::env::var("KINORA_TEST_DAV_PASSWORD").ok()?,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_streams_and_refuses_wrong_passwords() {
    let Some(src) = source() else {
        eprintln!("skipped: KINORA_TEST_DAV is not set (see scripts/webdav-test-server.sh)");
        return;
    };
    let dav = Arc::new(DavPool::new());
    assert!(dav.test(&src).await.unwrap() >= 1);
    let wrong = DavSource {
        password: "nope".into(),
        ..src.clone()
    };
    assert!(matches!(
        dav.test(&wrong).await,
        Err(NetworkError::AuthFailed)
    ));

    dav.register(7, src.clone());
    let movies = dav.list(7, "Movies").await.unwrap();
    assert!(movies[0].is_dir, "folders first: {movies:?}");
    assert!(
        movies
            .iter()
            .any(|e| e.name == "Harbour Lights (2019)" && e.is_dir)
    );
    let film = dav.list(7, "Movies/Harbour Lights (2019)").await.unwrap();
    let mkv = film
        .iter()
        .find(|e| e.name == "Harbour Lights (2019).mkv")
        .unwrap();
    assert!(mkv.size > 1000 && mkv.modified.is_some());
    assert!(matches!(
        dav.list(7, "Nope").await,
        Err(NetworkError::NotFound(_))
    ));

    // Through the scanner's interface and the proxy.
    let proxy = StreamProxy::start(Pools {
        smb: Arc::new(SmbPool::new()),
        dav: dav.clone(),
    })
    .await
    .unwrap();
    let fs = NetworkFs::new(
        Pools {
            smb: Arc::new(SmbPool::new()),
            dav: dav.clone(),
        },
        proxy.clone(),
    );
    let root = src.location.uri();
    let poster = format!("{root}/Movies/Harbour Lights (2019)/poster.jpg");
    let bytes = fs.read(&poster, 1 << 20).await.unwrap();
    assert_eq!(&bytes[..2], &[0xFF, 0xD8], "a JPEG");
    assert!(fs.read(&poster, 10).await.is_err(), "size limit");
    let url = fs
        .stream_url(&format!(
            "{root}/Movies/Harbour Lights (2019)/Harbour Lights (2019).mkv"
        ))
        .await
        .unwrap();
    assert!(proxy.owns(&url));
    let out = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            &url,
        ])
        .output()
        .await
        .unwrap();
    let duration: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0);
    assert!(duration > 1.0, "ffprobe through the proxy: {out:?}");
    assert!(fs.list(&format!("{root}/Movies")).await.unwrap().len() >= 2);
    assert!(fs.list("https://elsewhere/x").await.is_err());

    // A ticket opens its one file, and nothing once dropped.
    let ticket = proxy.ticket(7, "Movies/Harbour Lights (2019)/poster.jpg");
    assert!(
        !ticket
            .url()
            .contains(&url.split('/').nth(3).unwrap().to_string()),
        "not the proxy's own secret"
    );
    let get = |u: String| async move {
        let r = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(u)
            .send()
            .await
            .unwrap();
        let kind = r
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap().to_string());
        (r.status().as_u16(), kind)
    };
    assert_eq!(
        get(ticket.url().to_string()).await,
        (200, Some("image/jpeg".into()))
    );
    let mut other = ticket.url().rsplit_once('/').unwrap().0.to_string();
    other.push_str("/Harbour%20Lights%20(2019).mkv");
    assert_eq!(
        get(other).await,
        (200, Some("image/jpeg".into())),
        "the name in the URL does not choose the file"
    );
    let forged = format!(
        "http://127.0.0.1:{}/t/{}/poster.jpg",
        proxy.port(),
        "0".repeat(32)
    );
    assert_eq!(get(forged).await.0, 404);
    let kept = ticket.url().to_string();
    drop(ticket);
    assert_eq!(get(kept).await.0, 404, "a dropped ticket opens nothing");
}
