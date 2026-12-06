//! The plugin host against a real component: `tests/guest` built for
//! wasm32 and wrapped as a component, as a plugin author would.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use kinora_plugins::{Limits, MediaKind, Permission, PluginError, PluginHost, SearchQuery};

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
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), component).unwrap();
    let hosts: Vec<String> = network.iter().map(|h| format!("{h:?}")).collect();
    std::fs::write(
        dir.path().join("kinora-plugin.toml"),
        format!(
            "id = \"org.kinora.test\"\nname = \"Test\"\nversion = \"1.0.0\"\napi = \"0.1\"\n\
             kind = \"metadata-provider\"\ncomponent = \"plugin.wasm\"\n\
             [permissions]\nnetwork = [{}]\n",
            hosts.join(", ")
        ),
    )
    .unwrap();
    dir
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
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let head = String::from_utf8_lossy(&buf);
            let reply = if head.starts_with("GET /redirect") {
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\n\r\n".to_string()
            } else if head.starts_with("GET /huge") {
                let big = "x".repeat(2 << 20);
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{big}",
                    big.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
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
