use super::*;
use reqwest::{Client, StatusCode as Code};
use serde_json::Value;

#[test]
fn accepts_neighbors_and_only_the_expected_buttons() {
    let tv = Ipv4Addr::new(192, 168, 0, 9);
    assert!(http::neighbor(tv, Ipv4Addr::new(192, 168, 0, 5), 24));
    assert!(!http::neighbor(tv, Ipv4Addr::new(192, 168, 1, 5), 24));
    assert!(!http::neighbor(tv, Ipv4Addr::new(192, 168, 0, 129), 25));
    assert!(!http::neighbor(tv, tv, 24));
    assert!(!http::neighbor(tv, Ipv4Addr::new(8, 8, 8, 8), 1));
    for name in [
        "up", "down", "left", "right", "ok", "back", "toggle", "stop", "forward", "rewind",
    ] {
        let key = Key::parse(name).unwrap();
        assert_eq!(serde_json::to_value(key).unwrap(), name);
    }
    for name in [
        "enter", "approve", "install", "home", "settings", "type", "up/down", "",
    ] {
        assert!(Key::parse(name).is_none());
    }
}

#[tokio::test]
async fn refuses_public_and_wildcard_listeners() {
    for ip in [
        Ipv4Addr::LOCALHOST,
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::BROADCAST,
        Ipv4Addr::new(8, 8, 8, 8),
    ] {
        assert!(Remote::start(ip, 24).await.is_err());
    }
    assert!(
        Remote::start(Ipv4Addr::new(192, 168, 1, 1), 0)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn one_phone_one_approval_and_no_library_or_system_access() {
    let (remote, invitation, mut keys) = Remote::listen(Ipv4Addr::LOCALHOST, 8).await.unwrap();
    let (origin, secret) = invitation.url.split_once("/#").unwrap();
    let client = Client::builder().no_proxy().build().unwrap();
    let post = |path: &str, token: &str| {
        client
            .post(format!("{origin}/{path}"))
            .header("origin", origin)
            .bearer_auth(token)
    };
    let response = client.get(origin).send().await.unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(
        response.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    assert!(!response.text().await.unwrap().contains(secret));
    for path in ["api/items", "settings", "log", "approve", "key/ok"] {
        assert_eq!(
            client
                .get(format!("{origin}/{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            Code::NOT_FOUND
        );
    }
    let status = async |r: reqwest::RequestBuilder| r.send().await.unwrap().status();
    assert_eq!(status(post("pair", "no")).await, Code::FORBIDDEN);
    assert_eq!(status(post("pair?token=x", secret)).await, Code::FORBIDDEN);
    assert_eq!(
        status(post("pair", secret).header("host", "other.example")).await,
        Code::FORBIDDEN
    );
    assert_eq!(
        status(
            client
                .post(format!("{origin}/pair"))
                .header("origin", "http://other.example")
                .bearer_auth(secret)
        )
        .await,
        Code::FORBIDDEN
    );
    assert_eq!(status(post("key/ok", secret)).await, Code::FORBIDDEN);
    let response = post("pair", secret).send().await.unwrap();
    let pair: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
    let code = pair["code"].as_u64().unwrap() as u32;
    let token = pair["token"].as_str().unwrap();
    assert_ne!(token, secret);
    assert_eq!(remote.status(), Status::Pending { code });
    assert_eq!(status(post("pair", secret)).await, Code::FORBIDDEN);
    assert_eq!(status(post("status", token)).await, Code::ACCEPTED);
    assert_eq!(status(post("key/ok", token)).await, Code::FORBIDDEN);
    assert_eq!(status(post("approve", token)).await, Code::FORBIDDEN);
    assert!(keys.try_recv().is_err());
    assert!(!remote.approve(code + 1));
    assert!(remote.approve(code));
    assert!(!remote.approve(code));
    assert_eq!(remote.status(), Status::Connected);
    assert_eq!(status(post("status", token)).await, Code::NO_CONTENT);
    assert_eq!(status(post("key/up", secret)).await, Code::FORBIDDEN);
    assert_eq!(status(post("key/power", token)).await, Code::NOT_FOUND);
    assert_eq!(status(post("key/up", token)).await, Code::NO_CONTENT);
    assert_eq!(keys.try_recv().unwrap(), Key::Up);
    assert_eq!(status(post("disconnect", token)).await, Code::NO_CONTENT);
    assert_eq!(remote.status(), Status::Closed);
    assert!(keys.try_recv().is_err());
    drop(remote);
    tokio::task::yield_now().await;
    assert!(post("key/down", token).send().await.is_err());
}

#[test]
fn timeouts_close_scanning_confirmation_idle_and_busy_sessions() {
    let now = Instant::now();
    let mut session = Session {
        stage: Stage::Scanning,
        token: String::new(),
        peer: None,
        deadline: now + SCAN,
        limit: now + LIMIT,
        last_key: None,
        sender: mpsc::channel(1).0,
    };
    assert!(matches!(session.status(now), Status::Scanning { .. }));
    assert_eq!(session.status(now + SCAN), Status::Closed);
    session.stage = Stage::Pending(765432);
    session.deadline = now + CONFIRM;
    assert!(!session.approve(765432, now + CONFIRM));
    assert!(session.approve(765432, now));
    assert_eq!(session.status(now + IDLE), Status::Closed);
    session.deadline = now + LIMIT + IDLE;
    assert_eq!(session.status(now + LIMIT), Status::Closed);
}

/// Exercise the real LAN protocol and the shipped page together without
/// advertising an endpoint on a LAN. No production pairing bypass.
#[tokio::test]
#[ignore = "requires Python Playwright and Chromium"]
async fn browser_remote() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::time::timeout;
    let (remote, invitation, mut keys) = Remote::listen(Ipv4Addr::LOCALHOST, 8).await.unwrap();
    let mut child = tokio::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/test-phone-remote.py"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // Only the test's child process receives the ephemeral invitation.
    let mut input = child.stdin.take().unwrap();
    input.write_all(invitation.url.as_bytes()).await.unwrap();
    drop(input);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let second = Duration::from_secs(1);
    let code = timeout(45 * second, lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .expect("phone code");
    assert!(matches!(remote.status(), Status::Pending {code: shown} if shown.to_string() == code));
    assert!(keys.try_recv().is_err());
    assert!(remote.approve(code.parse().unwrap()));
    for key in [
        Key::Up,
        Key::Left,
        Key::Ok,
        Key::Right,
        Key::Down,
        Key::Back,
        Key::Rewind,
        Key::Toggle,
        Key::Forward,
        Key::Stop,
    ] {
        assert_eq!(timeout(15 * second, keys.recv()).await.unwrap(), Some(key));
    }
    assert!(
        timeout(20 * second, child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert_eq!(remote.status(), Status::Closed);
    assert!(keys.try_recv().is_err());
}
