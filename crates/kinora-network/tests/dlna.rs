//! Against a real DLNA server. Skipped (with a message) unless
//! KINORA_TEST_DLNA names its description URL; `scripts/dlna-test-server.sh`
//! starts minidlna over a folder holding the fixture media
//! (`Movies/Harbour Lights (2019)/…mkv`).

use std::time::Duration;

use kinora_network::{DlnaClient, DlnaEntry, NetworkError, dlna};

fn find<'a>(entries: &'a [DlnaEntry], title: &str) -> &'a DlnaEntry {
    entries
        .iter()
        .find(|e| e.title == title)
        .unwrap_or_else(|| {
            panic!(
                "no {title:?} in {:?}",
                entries.iter().map(|e| &e.title).collect::<Vec<_>>()
            )
        })
}

#[tokio::test]
async fn finds_browses_and_reads_a_media_server() {
    let Ok(location) = std::env::var("KINORA_TEST_DLNA") else {
        eprintln!("skipped: KINORA_TEST_DLNA is not set (see scripts/dlna-test-server.sh)");
        return;
    };
    let client = DlnaClient::new();
    let server = client.describe(&location).await.unwrap();
    assert!(server.udn.starts_with("uuid:"), "{server:?}");
    assert!(!server.name.is_empty());

    // The same server answers a search on the network (by another address
    // of the same machine, when it listens on several).
    let found = dlna::discover(Duration::from_secs(3)).await.unwrap();
    let mut discovered = None;
    for l in &found {
        if let Ok(s) = client.describe(l).await
            && s.udn == server.udn
        {
            discovered = Some(s);
        }
    }
    let server = discovered.unwrap_or_else(|| panic!("discovery found {found:?}"));

    // minidlna's folder view: root → "Browse Folders" → Movies → the film.
    let root = client.browse(&server, "0").await.unwrap();
    let folders = find(&root, "Browse Folders");
    assert!(folders.is_dir);
    let top = client.browse(&server, &folders.id).await.unwrap();
    let movies = client
        .browse(&server, &find(&top, "Movies").id)
        .await
        .unwrap();
    let film_dir = movies
        .iter()
        .find(|e| e.is_dir && e.title.starts_with("Harbour Lights"))
        .unwrap();
    let files = client.browse(&server, &film_dir.id).await.unwrap();
    let film = files
        .iter()
        .find(|e| e.playable() && e.size.is_some_and(|s| s > 1_000_000))
        .unwrap_or_else(|| panic!("{files:?}"));
    assert_eq!(film.kind, Some("video"));
    assert!(film.duration_ms.is_some_and(|d| d > 5_000), "{film:?}");

    // The file URL serves the file, with ranges.
    let url = film.url.as_ref().unwrap();
    let head = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(url)
        .header("Range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(head.status().as_u16(), 206);
    assert_eq!(
        head.bytes().await.unwrap().as_ref(),
        [0x1a, 0x45, 0xdf, 0xa3],
        "Matroska header"
    );

    assert!(matches!(
        client.browse(&server, "no-such-object").await,
        Err(NetworkError::NotFound(_))
    ));
}
