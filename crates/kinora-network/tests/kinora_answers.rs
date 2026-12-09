//! Answers from a Kinora server are untrusted. The client refuses answers
//! that are too big to keep, shortens a server's error text to one readable
//! line, and never panics on a missing field, a wrong type, a very long
//! string or invalid UTF-8.
//!
//! Every answer here comes from a canned loopback server; no real Kinora
//! server or network is needed.

use kinora_network::kinora::normalize_url;
use kinora_network::{NetworkError, ServerClient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Start a server that answers each request with the next `(status, body)`
/// of `answers`, in order, and return its base URL.
async fn canned(answers: Vec<(u16, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = normalize_url(&format!("{}/", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move {
        let mut answers = answers.into_iter();
        while let Ok((mut sock, _)) = listener.accept().await {
            let Some((status, body)) = answers.next() else {
                break;
            };
            // Read the request head; the bodies here are short and not
            // needed by the canned answer.
            let mut head = Vec::new();
            let mut buf = [0u8; 4096];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            let reason = match status {
                200 => "OK",
                400 => "Bad Request",
                401 => "Unauthorized",
                403 => "Forbidden",
                404 => "Not Found",
                _ => "Internal Server Error",
            };
            let answer = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(answer.as_bytes()).await;
            let _ = sock.write_all(&body).await;
            let _ = sock.shutdown().await;
        }
    });
    base
}

/// An answer that must be refused; a kept answer is a failed test without
/// printing the (possibly huge) value.
/// Start a server that answers the next request with `status`, the
/// extra `headers` and `body`, then stops; return its base URL.
async fn canned_with(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = normalize_url(&format!("{}/", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move {
        let Ok((mut sock, _)) = listener.accept().await else {
            return;
        };
        let mut head = Vec::new();
        let mut buf = [0u8; 4096];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            head.extend_from_slice(&buf[..n]);
        }
        let extra: String = headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        let answer = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/octet-stream\r\n\
             Content-Length: {}\r\n{extra}Connection: close\r\n\r\n",
            body.len()
        );
        let _ = sock.write_all(answer.as_bytes()).await;
        let _ = sock.write_all(&body).await;
        let _ = sock.shutdown().await;
    });
    base
}

fn refused<T>(result: Result<T, NetworkError>) -> NetworkError {
    match result {
        Ok(_) => panic!("the client kept an answer that is too large"),
        Err(e) => e,
    }
}

/// The text of an `Unreachable` error (any other error is a failed test).
fn unreachable_text(err: NetworkError) -> String {
    match err {
        NetworkError::Unreachable(message) => message,
        other => panic!("expected Unreachable, got {other:?}"),
    }
}

#[tokio::test]
async fn a_huge_list_is_refused() {
    let mut body = String::with_capacity(1 << 20);
    body.push('[');
    for i in 0..500_001 {
        if i > 0 {
            body.push(',');
        }
        body.push('0');
    }
    body.push(']');
    let base = canned(vec![(200, body.into_bytes())]).await;
    let err = refused(
        ServerClient::new()
            .get(&base, "token", "/api/items/query")
            .await,
    );
    assert_eq!(unreachable_text(err), "the server's answer is too large");
}

#[tokio::test]
async fn a_page_of_items_is_kept() {
    let mut body = String::from("[");
    for i in 0..500 {
        if i > 0 {
            body.push(',');
        }
        body.push_str("{\"id\":1,\"title\":\"Heat\"}");
    }
    body.push(']');
    let base = canned(vec![(200, body.into_bytes())]).await;
    let value = ServerClient::new()
        .get(&base, "token", "/api/items/query")
        .await
        .unwrap();
    assert_eq!(value.as_array().map(Vec::len), Some(500));
    assert_eq!(value[499]["title"], "Heat");
}

#[tokio::test]
async fn a_very_long_string_is_refused() {
    let body = format!("{{\"title\":\"{}\"}}", "x".repeat((1 << 20) + 1));
    let base = canned(vec![(200, body.into_bytes())]).await;
    let err = refused(
        ServerClient::new()
            .get(&base, "token", "/api/items/1")
            .await,
    );
    assert_eq!(unreachable_text(err), "the server's answer is too large");
}

#[tokio::test]
async fn a_deeply_nested_answer_is_refused() {
    let body = format!("{}{}", "[".repeat(100), "]".repeat(100));
    let base = canned(vec![(200, body.into_bytes())]).await;
    let err = refused(
        ServerClient::new()
            .get(&base, "token", "/api/items/1")
            .await,
    );
    assert_eq!(unreachable_text(err), "the server's answer is too large");

    // Past serde's own limit the answer does not parse; either way it is
    // an error and not a panic.
    let body = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let base = canned(vec![(200, body.into_bytes())]).await;
    let err = refused(
        ServerClient::new()
            .get(&base, "token", "/api/items/1")
            .await,
    );
    let text = unreachable_text(err);
    assert!(!text.is_empty() && text.chars().count() < 200, "{text}");
}

#[tokio::test]
async fn invalid_utf8_is_an_error_not_a_panic() {
    let body = b"{\"title\":\"\xff\"}".to_vec();
    let base = canned(vec![(200, body)]).await;
    let err = ServerClient::new()
        .get(&base, "token", "/api/items/1")
        .await
        .unwrap_err();
    let text = unreachable_text(err);
    assert!(!text.is_empty() && text.chars().count() < 200, "{text}");
}

#[tokio::test]
async fn missing_fields_and_wrong_types_are_kept() {
    let body = br#"{"id":"not a number","poster":[],"folders":[1,"x"]}"#.to_vec();
    let base = canned(vec![(200, body)]).await;
    let value = ServerClient::new()
        .get(&base, "token", "/api/libraries")
        .await
        .unwrap();
    assert!(value["name"].is_null());
    assert!(value["folders"].is_array());
}

#[tokio::test]
async fn a_health_answer_that_is_not_kinora_is_refused() {
    for body in [
        b"{}".to_vec(),
        b"{\"name\":5}".to_vec(),
        b"[]".to_vec(),
        b"not json".to_vec(),
    ] {
        let base = canned(vec![(200, body)]).await;
        let err = ServerClient::new()
            .sign_in(&base, "Ada", "pw")
            .await
            .unwrap_err();
        assert_eq!(unreachable_text(err), "this address is not a Kinora server");
    }
}

#[tokio::test]
async fn a_sign_in_answer_without_a_token_is_an_error() {
    let health = br#"{"name":"Kinora"}"#.to_vec();
    for body in [
        b"{}".to_vec(),
        b"{\"token\":5}".to_vec(),
        b"{\"token\":\"\"}".to_vec(),
        format!("{{\"token\":\"{}\"}}", "x".repeat(129)).into_bytes(),
    ] {
        let base = canned(vec![(200, health.clone()), (200, body)]).await;
        let err = ServerClient::new()
            .sign_in(&base, "Ada", "pw")
            .await
            .unwrap_err();
        assert_eq!(unreachable_text(err), "the server sent no token");
    }
}

#[tokio::test]
async fn wrong_user_fields_fall_back_to_the_typed_name() {
    let health = br#"{"name":"Kinora"}"#.to_vec();
    for user in [
        br#"{"name":5,"isAdmin":"yes"}"#.to_vec(),
        br#"{}"#.to_vec(),
        br#"{"name":"","isAdmin":false}"#.to_vec(),
        br#""Ada""#.to_vec(),
    ] {
        let body = format!(
            "{{\"token\":\"tok\",\"user\":{}}}",
            String::from_utf8(user).unwrap()
        );
        let base = canned(vec![(200, health.clone()), (200, body.into_bytes())]).await;
        let signed = ServerClient::new()
            .sign_in(&base, "typed", "pw")
            .await
            .unwrap();
        assert_eq!(signed.token, "tok");
        assert_eq!(signed.user_name, "typed");
        assert!(!signed.is_admin);
    }
}

#[tokio::test]
async fn a_long_user_name_is_cut() {
    let health = br#"{"name":"Kinora"}"#.to_vec();
    let body = format!(
        "{{\"token\":\"tok\",\"user\":{{\"name\":\"{}\"}}}}",
        "A".repeat(10_000)
    );
    let base = canned(vec![(200, health), (200, body.into_bytes())]).await;
    let signed = ServerClient::new()
        .sign_in(&base, "typed", "pw")
        .await
        .unwrap();
    assert_eq!(signed.user_name, "A".repeat(64));
}

#[tokio::test]
async fn a_long_error_message_is_one_short_line() {
    let body = format!("{{\"error\":\"{}\"}}", "x".repeat(60_000));
    let base = canned(vec![(400, body.into_bytes())]).await;
    let err = ServerClient::new()
        .get(&base, "token", "/api/items/query")
        .await
        .unwrap_err();
    let text = unreachable_text(err);
    assert!(text.starts_with("the server answered: xxx"), "{text}");
    assert!(text.ends_with('…'), "a cut message is marked: {text}");
    assert!(text.chars().count() < 300, "{}", text.chars().count());
}

#[tokio::test]
async fn a_server_error_is_one_readable_line() {
    let body = b"{\"error\":\"first\\nsecond\\tthird\"}".to_vec();
    let base = canned(vec![(404, body)]).await;
    let err = ServerClient::new()
        .get(&base, "token", "/api/items/999")
        .await
        .unwrap_err();
    assert!(
        matches!(err, NetworkError::NotFound(ref m) if m == "first second third"),
        "{err:?}"
    );

    let body = b"{\"error\":\"\xff\"}".to_vec();
    let base = canned(vec![(400, body)]).await;
    let err = ServerClient::new()
        .get(&base, "token", "/api/items/999")
        .await
        .unwrap_err();
    assert_eq!(
        unreachable_text(err),
        "the server answered: 400 Bad Request"
    );
}

#[tokio::test]
async fn a_partial_answer_that_starts_elsewhere_is_refused() {
    // Asked for byte 1000, the server answers from byte 0. Appending it
    // would corrupt the copy, so it is refused before anything is written.
    let base = canned_with(
        206,
        vec![("Content-Range".into(), "bytes 0-499/1000".into())],
        vec![7; 500],
    )
    .await;
    let err = ServerClient::new()
        .transfer(&base, "token", "/api/items/1/stream", 1_000)
        .await
        .unwrap_err();
    assert_eq!(
        unreachable_text(err),
        "the server sent the file from byte 0 instead of byte 1000"
    );
}

#[tokio::test]
async fn a_partial_answer_without_a_range_is_refused() {
    let base = canned_with(206, vec![], vec![7; 500]).await;
    let err = ServerClient::new()
        .transfer(&base, "token", "/api/items/1/stream", 1_000)
        .await
        .unwrap_err();
    assert_eq!(
        unreachable_text(err),
        "the server sent part of the file without saying which part"
    );
}

#[tokio::test]
async fn a_partial_answer_says_how_many_bytes_follow() {
    let base = canned_with(
        206,
        vec![("Content-Range".into(), "bytes 1000-1499/2000".into())],
        vec![7; 500],
    )
    .await;
    let transfer = ServerClient::new()
        .transfer(&base, "token", "/api/items/1/stream", 1_000)
        .await
        .unwrap();
    assert!(transfer.resumed);
    assert_eq!(transfer.total, Some(2000));
    assert_eq!(transfer.expected, Some(500));
    // A range the server cannot read is refused the same way as no range.
    let base = canned_with(
        206,
        vec![("Content-Range".into(), "bytes 1000-999/2000".into())],
        vec![7; 500],
    )
    .await;
    let err = ServerClient::new()
        .transfer(&base, "token", "/api/items/1/stream", 1_000)
        .await
        .unwrap_err();
    assert_eq!(
        unreachable_text(err),
        "the server sent part of the file without saying which part"
    );
}
