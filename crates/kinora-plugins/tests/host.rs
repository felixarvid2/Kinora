//! The plugin host against a real component: `tests/guest` built for
//! wasm32 and wrapped as a component, as a plugin author would.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use kinora_plugins::{
    ActionItem, ActionOutcome, Limits, MediaKind, Permission, PluginError, PluginHost, SearchQuery,
    SubtitleFormat, SubtitleQuery, check_link,
};

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))
        .join("plugin-guests")
}

/// Build the guest for `target` and return the component's bytes.
fn build_guest(target: &str) -> Vec<u8> {
    build("tests/guest", "kinora_test_guest", target)
}

/// Build the plugin crate in `dir` (relative to this crate) for `target`
/// and return its component.
fn build(dir: &str, artifact: &str, target: &str) -> Vec<u8> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(dir)
        .join("Cargo.toml");
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "build",
            "-q",
            "--release",
            "--target",
            target,
            "--manifest-path",
        ])
        .arg(&manifest)
        .arg("--target-dir")
        .arg(target_dir())
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("cargo runs");
    assert!(status.success(), "{dir} did not build for {target}");
    let module =
        std::fs::read(target_dir().join(format!("{target}/release/{artifact}.wasm"))).unwrap();
    if target == "wasm32-wasip2" {
        // rustc already made a component.
        return module;
    }
    wit_component::ComponentEncoder::default()
        .module(&module)
        .unwrap()
        .validate(true)
        .encode()
        .unwrap()
}

fn guest() -> &'static [u8] {
    static GUEST: OnceLock<Vec<u8>> = OnceLock::new();
    GUEST.get_or_init(|| build_guest("wasm32-unknown-unknown"))
}

/// A plugin folder with `component` and a manifest asking for `network`.
fn plugin_dir(component: &[u8], network: &[&str]) -> tempfile::TempDir {
    plugin_dir_of("metadata-provider", component, network)
}

/// The same, for a plugin of `kind`.
fn plugin_dir_of(kind: &str, component: &[u8], network: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), component).unwrap();
    let hosts: Vec<String> = network.iter().map(|h| format!("{h:?}")).collect();
    std::fs::write(
        dir.path().join("kinora-plugin.toml"),
        format!(
            "id = \"org.kinora.test\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = \"0.1\"\n\
             kind = \"{kind}\"\ncomponent = \"plugin.wasm\"\n\
             [permissions]\nnetwork = [{}]\n",
            hosts.join(", ")
        ),
    )
    .unwrap();
    dir
}

/// The request line and headers, read to the blank line that ends them, so
/// the socket is never closed with part of a request unread (which resets
/// the connection before the client has the answer). The servers answer one
/// request per connection and say so (`Connection: close`), or the client
/// would send its next request on a connection they have closed.
fn read_head(s: &mut std::net::TcpStream) -> String {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 64 * 1024 {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    String::from_utf8_lossy(&head).into_owned()
}

fn query(title: &str) -> SearchQuery {
    SearchQuery {
        kind: MediaKind::Movie,
        title: title.into(),
        year: Some(1995),
    }
}

fn limits() -> Limits {
    Limits {
        fuel: 200_000_000,
        memory_bytes: 32 << 20,
        ..Limits::default()
    }
}

/// Answers every request with `body` and counts them.
fn http_server(body: &'static str) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let head = read_head(&mut s);
            let reply = if head.starts_with("GET /redirect") {
                "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\n\r\n".to_string()
            } else if head.starts_with("GET /poster.png") {
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: image/png\r\nContent-Length: 4\r\n\r\nPNG!"
                    .to_string()
            } else if head.starts_with("GET /huge") {
                let big = "x".repeat(2 << 20);
                format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{big}",
                    big.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    (format!("127.0.0.1:{port}"), hits)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_answers_a_search() {
    let dir = plugin_dir(guest(), &[]);
    let host = PluginHost::new(limits()).unwrap();
    let plugin = Arc::new(host.load(dir.path(), &[]).unwrap());
    assert_eq!(plugin.manifest().id, "org.kinora.test");
    let found = plugin.search(query("Heat")).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Heat");
    assert_eq!(found[0].year, Some(1995));
    assert_eq!(found[0].genres, ["Drama"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_plugin_returns_is_cut_to_size() {
    let dir = plugin_dir(guest(), &["images.example.org"]);
    let host = PluginHost::new(limits()).unwrap();
    let plugin = Arc::new(host.load(dir.path(), &[]).unwrap());
    let found = plugin.search(query("many")).await.unwrap();
    assert_eq!(
        found[1].poster_url, None,
        "an image on a host not granted is dropped"
    );
    let grant = Permission::Network("images.example.org".into());
    let plugin = Arc::new(host.load(dir.path(), &[grant]).unwrap());
    let found = plugin.search(query("many")).await.unwrap();
    assert_eq!(found.len(), 50, "at most 50 candidates");
    assert_eq!(found[0].title, "item 0", "control characters are dropped");
    assert_eq!(found[0].year, None, "an impossible year is dropped");
    assert_eq!(found[0].poster_url, None, "only http(s) images");
    assert!(!plugin.may_fetch("http://images.example.org:8080/p.jpg"));
    assert_eq!(
        found[1].poster_url.as_deref(),
        Some("https://images.example.org/p.jpg")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn runaway_plugins_end_only_their_own_call() {
    let dir = plugin_dir(guest(), &[]);
    let plugin = Arc::new(
        PluginHost::new(limits())
            .unwrap()
            .load(dir.path(), &[])
            .unwrap(),
    );

    let started = Instant::now();
    let err = plugin.search(query("loop")).await.unwrap_err();
    assert!(matches!(err, PluginError::OutOfFuel), "{err}");
    assert!(started.elapsed() < Duration::from_secs(30));

    let err = plugin.search(query("grow")).await.unwrap_err();
    assert!(
        matches!(err, PluginError::Trap(_)),
        "memory is capped: {err}"
    );

    let err = plugin.search(query("panic")).await.unwrap_err();
    assert!(matches!(err, PluginError::Trap(_)), "{err}");

    let err = plugin.search(query("error")).await.unwrap_err();
    assert!(
        matches!(&err, PluginError::Plugin(m) if m == "nothing here"),
        "{err}"
    );

    // The same plugin still works: every call has its own instance.
    assert_eq!(plugin.search(query("Heat")).await.unwrap()[0].title, "Heat");
}

#[tokio::test(flavor = "multi_thread")]
async fn host_calls_cannot_keep_a_plugin_running() {
    let (addr, hits) = http_server("ok");
    let dir = plugin_dir(guest(), &[&addr]);
    // Plenty of fuel, so only the host's own limits can end these calls.
    let generous = Limits {
        fuel: u64::MAX / 2,
        call_time: Duration::from_secs(2),
        ..limits()
    };
    let host = PluginHost::new(generous).unwrap();
    let plugin = Arc::new(host.load(dir.path(), &[]).unwrap());

    let err = plugin.search(query("chatter")).await.unwrap_err();
    assert!(
        matches!(&err, PluginError::Trap(m) if m.contains("logged too much")),
        "{err}"
    );

    // Refused requests count against the limit too.
    let started = Instant::now();
    let err = plugin
        .search(query(&format!("hammer http://{addr}/")))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Trap(m) if m.contains("too many requests")),
        "{err}"
    );
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(started.elapsed() < Duration::from_secs(2));

    // Wasm that never calls the host stops at the wall-clock limit.
    let started = Instant::now();
    let err = plugin.search(query("loop")).await.unwrap_err();
    assert!(
        matches!(&err, PluginError::Trap(m) if m.contains("ran out of time")),
        "{err}"
    );
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(1500) && took < Duration::from_secs(6),
        "{took:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn posters_come_only_from_granted_hosts() {
    let (addr, hits) = http_server(r#"{"ok":true}"#);
    let (other, other_hits) = http_server("other");
    let dir = plugin_dir(guest(), &[&addr, &other]);
    let plugin = PluginHost::new(limits())
        .unwrap()
        .load(dir.path(), &[Permission::Network(addr.clone())])
        .unwrap();

    let (bytes, kind) = plugin
        .fetch_image(&format!("http://{addr}/poster.png"))
        .await
        .unwrap();
    assert_eq!(bytes, b"PNG!");
    assert_eq!(kind.as_deref(), Some("image/png"));
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

    // Not an image, a redirect, or a host that was asked for but not granted.
    for url in [
        format!("http://{addr}/data"),
        format!("http://{addr}/redirect"),
        format!("http://{other}/poster.png"),
        "file:///etc/passwd".to_string(),
    ] {
        assert!(plugin.fetch_image(&url).await.is_err(), "{url}");
    }
    assert_eq!(other_hits.load(std::sync::atomic::Ordering::SeqCst), 0);

    let small = Limits {
        image_bytes: 3,
        ..limits()
    };
    let plugin = PluginHost::new(small)
        .unwrap()
        .load(dir.path(), &[Permission::Network(addr.clone())])
        .unwrap();
    let err = plugin
        .fetch_image(&format!("http://{addr}/poster.png"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("larger than"), "{err}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn plugin_files_must_be_regular_files() {
    let host = PluginHost::new(limits()).unwrap();
    let dir = plugin_dir(guest(), &[]);
    let elsewhere = tempfile::tempdir().unwrap();
    let real = elsewhere.path().join("kinora-plugin.toml");
    std::fs::rename(dir.path().join("kinora-plugin.toml"), &real).unwrap();
    std::os::unix::fs::symlink(&real, dir.path().join("kinora-plugin.toml")).unwrap();
    assert!(matches!(
        host.load(dir.path(), &[]).unwrap_err(),
        PluginError::Manifest(_)
    ));

    let dir = plugin_dir(guest(), &[]);
    let real = elsewhere.path().join("plugin.wasm");
    std::fs::rename(dir.path().join("plugin.wasm"), &real).unwrap();
    std::os::unix::fs::symlink(&real, dir.path().join("plugin.wasm")).unwrap();
    assert!(matches!(
        host.load(dir.path(), &[]).unwrap_err(),
        PluginError::Load(_)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_has_no_filesystem() {
    let dir = plugin_dir(guest(), &[]);
    let plugin = Arc::new(
        PluginHost::new(limits())
            .unwrap()
            .load(dir.path(), &[])
            .unwrap(),
    );
    let err = plugin
        .search(query("read /etc/hostname"))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Plugin(m) if m.starts_with("cannot read")),
        "{err}"
    );

    // Built against WASI, the plugin imports the filesystem and more,
    // which the host does not offer: it is refused at load.
    let wasi = plugin_dir(&build_guest("wasm32-wasip2"), &[]);
    let err = PluginHost::new(limits())
        .unwrap()
        .load(wasi.path(), &[])
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Trap(m) if m.contains("wasi")),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_reaches_only_granted_hosts() {
    let (addr, hits) = http_server(r#"{"ok":true}"#);
    let (other, other_hits) = http_server("other");
    let dir = plugin_dir(guest(), &[&addr, &other]);
    let host = PluginHost::new(limits()).unwrap();

    // Asked for but not granted: refused without a request.
    let plugin = Arc::new(host.load(dir.path(), &[]).unwrap());
    let err = plugin
        .search(query(&format!("fetch http://{addr}/films")))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Plugin(m) if m.contains("not granted")),
        "{err}"
    );
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);

    // Granted.
    let grant = Permission::Network(addr.clone());
    let plugin = Arc::new(host.load(dir.path(), std::slice::from_ref(&grant)).unwrap());
    let found = plugin
        .search(query(&format!("fetch http://{addr}/films")))
        .await
        .unwrap();
    assert_eq!(
        found[0].overview.as_deref(),
        Some(r#"200 application/json {"ok":true}"#)
    );

    for url in [
        format!("http://{other}/"),        // asked for, not granted
        "http://127.0.0.1:9/".to_string(), // another port on the same address
        format!("http://user:pw@{addr}/"), // credentials
        "file:///etc/passwd".to_string(),
        format!("ftp://{addr}/"),
    ] {
        let err = plugin
            .search(query(&format!("fetch {url}")))
            .await
            .unwrap_err();
        assert!(matches!(err, PluginError::Plugin(_)), "{url}: {err}");
    }
    assert_eq!(other_hits.load(std::sync::atomic::Ordering::SeqCst), 0);

    // Redirects are not followed, so they cannot lead elsewhere.
    let found = plugin
        .search(query(&format!("fetch http://{addr}/redirect")))
        .await
        .unwrap();
    assert!(found[0].overview.as_deref().unwrap().starts_with("302"));

    // Bodies are capped.
    let small = Limits {
        body_bytes: 1 << 20,
        ..limits()
    };
    let plugin = Arc::new(
        PluginHost::new(small)
            .unwrap()
            .load(dir.path(), std::slice::from_ref(&grant))
            .unwrap(),
    );
    let err = plugin
        .search(query(&format!("fetch http://{addr}/huge")))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Plugin(m) if m.contains("larger than")),
        "{err}"
    );

    // A grant the plugin did not ask for is refused.
    let err = host
        .load(dir.path(), &[Permission::Network("api.example.org".into())])
        .unwrap_err();
    assert!(matches!(err, PluginError::Permission(_)), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_plugins_are_refused_at_load() {
    let host = PluginHost::new(limits()).unwrap();
    let dir = plugin_dir(b"not wasm", &[]);
    assert!(matches!(
        host.load(dir.path(), &[]).unwrap_err(),
        PluginError::Load(_)
    ));
    let dir = plugin_dir(guest(), &[]);
    std::fs::remove_file(dir.path().join("plugin.wasm")).unwrap();
    assert!(matches!(
        host.load(dir.path(), &[]).unwrap_err(),
        PluginError::Load(_)
    ));
    std::fs::write(dir.path().join("kinora-plugin.toml"), "id = \"x\"").unwrap();
    assert!(matches!(
        host.load(dir.path(), &[]).unwrap_err(),
        PluginError::Manifest(_)
    ));
}

/// The example plugin from `plugins/tvmaze-example`, with its own manifest.
fn example() -> tempfile::TempDir {
    let component = build(
        "../../plugins/tvmaze-example",
        "kinora_plugin_tvmaze_example",
        "wasm32-unknown-unknown",
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), component).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/tvmaze-example/kinora-plugin.toml"),
        dir.path().join("kinora-plugin.toml"),
    )
    .unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn the_example_plugin_needs_its_network_grant() {
    let dir = example();
    let host = PluginHost::new(Limits::default()).unwrap();
    let plugin = Arc::new(host.load(dir.path(), &[]).unwrap());
    assert_eq!(
        plugin.manifest().requested(),
        [
            Permission::Network("api.tvmaze.com".into()),
            Permission::Network("static.tvmaze.com".into())
        ]
    );
    let show = SearchQuery {
        kind: MediaKind::Show,
        title: "Northern Lights".into(),
        year: None,
    };
    let err = plugin.search(show).await.unwrap_err();
    assert!(
        matches!(&err, PluginError::Plugin(m) if m.contains("api.tvmaze.com was not granted")),
        "{err}"
    );
    // Films are not its business: no request at all.
    assert!(plugin.search(query("Heat")).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "talks to the real TVmaze API"]
async fn the_example_plugin_finds_a_show_on_tvmaze() {
    let dir = example();
    let host = PluginHost::new(Limits::default()).unwrap();
    let granted = [
        Permission::Network("api.tvmaze.com".into()),
        Permission::Network("static.tvmaze.com".into()),
    ];
    let plugin = Arc::new(host.load(dir.path(), &granted).unwrap());
    let show = SearchQuery {
        kind: MediaKind::Show,
        title: "Northern Exposure".into(),
        year: None,
    };
    let found = plugin.search(show).await.unwrap();
    let hit = found
        .iter()
        .find(|c| c.title == "Northern Exposure")
        .expect("found");
    assert_eq!(hit.year, Some(1990));
    assert!(
        hit.poster_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://static.tvmaze.com/"))
    );
}

fn subtitle_guest() -> &'static [u8] {
    static GUEST: OnceLock<Vec<u8>> = OnceLock::new();
    GUEST.get_or_init(|| {
        build(
            "tests/subtitle-guest",
            "kinora_test_subtitle_guest",
            "wasm32-unknown-unknown",
        )
    })
}

/// Serves the files the subtitle guest offers.
fn subtitle_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let head = read_head(&mut s);
            let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
            let body: Vec<u8> = match path.as_str() {
                "/good.srt" => "\u{feff}1\n00:00:01,000 --> 00:00:02,000\nHello\n".into(),
                "/latin.srt" => b"1\n00:00:01,000 --> 00:00:02,000\nHej d\xe5 \x96 \x80\n".to_vec(),
                "/good.vtt" => "WEBVTT\n\n00:01.000 --> 00:02.000\nHello\n".into(),
                "/page.srt" => "<html><body>Not found</body></html>".into(),
                "/big.srt" => {
                    let mut b = b"1\n00:00:01,000 --> 00:00:02,000\n".to_vec();
                    b.resize(kinora_plugins::MAX_SUBTITLE_BYTES + 1, b'x');
                    b
                }
                _ => {
                    let _ = s.write_all(
                        b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
                    );
                    continue;
                }
            };
            let _ = s.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = s.write_all(&body);
        }
    });
    format!("127.0.0.1:{port}")
}

#[tokio::test(flavor = "multi_thread")]
async fn subtitle_plugins_find_and_fetch_checked_subtitles() {
    let addr = subtitle_server();
    let dir = plugin_dir_of("subtitle-provider", subtitle_guest(), &[&addr]);
    let host = PluginHost::new(Limits {
        body_bytes: 8 << 20,
        ..limits()
    })
    .unwrap();
    let plugin = Arc::new(
        host.load(dir.path(), &[Permission::Network(addr.clone())])
            .unwrap(),
    );
    let found = plugin
        .search_subtitles(SubtitleQuery {
            title: format!("http://{addr}"),
            season: Some(1),
            episode: Some(2),
            languages: vec!["sv".into()],
            file_name: Some("Show S01E02.mkv".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    // The result in a format Kinora does not load is left out.
    assert_eq!(found.len(), 6, "{found:?}");
    assert_eq!(found[0].name, "Good S01E02 for Show S01E02.mkv");
    assert_eq!(found[0].language, "sv");
    assert_eq!(found[1].format, SubtitleFormat::Srt, "SubRip is srt");
    assert_eq!(found[2].format, SubtitleFormat::Vtt);
    assert_eq!(found[5].language, "enscript", "only letters are kept");

    let get = |n: usize| plugin.download_subtitle(found[n].id.clone(), found[n].format);
    let good = get(0).await.unwrap();
    assert!(good.starts_with("1\n00:00:01,000 --> "), "no BOM: {good:?}");
    let latin = get(1).await.unwrap();
    assert!(latin.contains("Hej då – €"), "{latin:?}");
    assert!(get(2).await.unwrap().starts_with("WEBVTT"));
    let page = get(3).await.unwrap_err().to_string();
    assert!(page.contains("not a srt subtitle"), "{page}");
    let big = get(4).await.unwrap_err().to_string();
    assert!(big.contains("larger than"), "{big}");
    // A plugin that never returns is stopped.
    assert!(matches!(
        get(5).await.unwrap_err(),
        PluginError::OutOfFuel | PluginError::Trap(_)
    ));
    // A file on a host the user did not grant cannot be fetched.
    let elsewhere = plugin
        .download_subtitle("http://127.0.0.1:9/x.srt".into(), SubtitleFormat::Srt)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        elsewhere.contains("not granted") || elsewhere.contains("not allowed"),
        "{elsewhere}"
    );
    // A Vtt check: an srt file offered as vtt is refused.
    assert!(
        plugin
            .download_subtitle(found[0].id.clone(), SubtitleFormat::Vtt)
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_are_held_to_their_kind() {
    let host = PluginHost::new(limits()).unwrap();
    // A subtitle component that says it is a metadata plugin does not load.
    let wrong = plugin_dir(subtitle_guest(), &[]);
    assert!(matches!(
        host.load(wrong.path(), &[]).unwrap_err(),
        PluginError::Trap(_) | PluginError::Load(_)
    ));
    // A metadata plugin is not asked for subtitles, nor the other way round.
    let meta_dir = plugin_dir(guest(), &[]);
    let meta = Arc::new(host.load(meta_dir.path(), &[]).unwrap());
    assert!(
        meta.search_subtitles(SubtitleQuery::default())
            .await
            .is_err()
    );
    let sub_dir = plugin_dir_of("subtitle-provider", subtitle_guest(), &[]);
    let sub = Arc::new(host.load(sub_dir.path(), &[]).unwrap());
    assert!(sub.search(query("Heat")).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn responses_up_to_the_body_limit_reach_the_plugin() {
    // 2 MiB is under the default 4 MiB body limit; copying it into the
    // plugin used to run out of host-call fuel (1 MiB) and end the call.
    let (addr, _) = http_server("{}");
    let dir = plugin_dir(guest(), &[&addr]);
    let host = PluginHost::new(limits()).unwrap();
    let plugin = Arc::new(
        host.load(dir.path(), &[Permission::Network(addr.clone())])
            .unwrap(),
    );
    let found = plugin
        .search(query(&format!("fetch http://{addr}/huge")))
        .await
        .unwrap();
    assert!(found[0].overview.as_deref().unwrap().starts_with("200 "));
}

fn action_guest() -> &'static [u8] {
    static GUEST: OnceLock<Vec<u8>> = OnceLock::new();
    GUEST.get_or_init(|| {
        build(
            "tests/action-guest",
            "kinora_test_action_guest",
            "wasm32-unknown-unknown",
        )
    })
}

fn heat() -> ActionItem {
    ActionItem {
        kind: "movie".into(),
        title: "Heat (Director's cut)".into(),
        year: Some(1995),
        external_ids: vec![("imdb".into(), "tt0113277".into())],
        ..ActionItem::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn item_action_plugins_offer_checked_actions() {
    let host = PluginHost::new(limits()).unwrap();
    let dir = plugin_dir_of("item-actions", action_guest(), &[]);
    let plugin = Arc::new(host.load(dir.path(), &[]).unwrap());

    // Actions without an id or a label are dropped.
    let offered = plugin.item_actions(heat()).await.unwrap();
    let ids: Vec<&str> = offered.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["wiki", "info", "bad-link", "user-link", "fail"]);
    assert_eq!(offered[0].label, "Open on Example Wiki");
    // At most ten, and none when the plugin has nothing for the item.
    let many = ActionItem {
        title: "many".into(),
        ..heat()
    };
    assert_eq!(plugin.item_actions(many).await.unwrap().len(), 10);
    let show = ActionItem {
        kind: "show".into(),
        ..heat()
    };
    assert!(plugin.item_actions(show).await.unwrap().is_empty());

    // The item reaches the plugin; links come back checked.
    assert_eq!(
        plugin.run_action("wiki".into(), heat()).await.unwrap(),
        ActionOutcome::OpenUrl(
            "https://wiki.example.org/Heat__Director_s_cut_?imdb=tt0113277".into()
        )
    );
    // Control characters are taken out of messages.
    assert_eq!(
        plugin.run_action("info".into(), heat()).await.unwrap(),
        ActionOutcome::Message("Heat (Director's cut) is a movie from 1995".into())
    );
    let bad = plugin
        .run_action("bad-link".into(), heat())
        .await
        .unwrap_err();
    assert!(bad.to_string().contains("not a web page"), "{bad}");
    let user = plugin
        .run_action("user-link".into(), heat())
        .await
        .unwrap_err();
    assert!(user.to_string().contains("user name"), "{user}");
    let failed = plugin.run_action("fail".into(), heat()).await.unwrap_err();
    assert!(matches!(failed, PluginError::Plugin(m) if m == "this action always fails"));

    // An action plugin is not asked for metadata or subtitles, nor a
    // metadata plugin for actions.
    assert!(plugin.search(query("Heat")).await.is_err());
    assert!(
        plugin
            .search_subtitles(SubtitleQuery::default())
            .await
            .is_err()
    );
    let meta_dir = plugin_dir(guest(), &[]);
    let meta = Arc::new(host.load(meta_dir.path(), &[]).unwrap());
    assert!(meta.item_actions(heat()).await.is_err());
}

#[test]
fn only_plain_web_links_are_opened() {
    assert_eq!(
        check_link("https://example.org/a b").unwrap(),
        "https://example.org/a%20b"
    );
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "kinora://x",
        "https://user:pw@example.org/",
        "https://example.org@evil.example/",
        "not a url",
    ] {
        assert!(check_link(bad).is_err(), "{bad}");
    }
    assert!(check_link(&format!("https://example.org/{}", "a".repeat(2000))).is_err());
}
