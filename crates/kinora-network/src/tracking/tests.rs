use super::*;
use serde_json::json;
use std::collections::BTreeMap;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

async fn fixture(replies: Vec<(u16, Value)>) -> (Tracker, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url: &'static str = format!("http://{}", listener.local_addr().unwrap()).leak();
    let task = tokio::spawn(async move {
        let mut captured = vec![];
        for (code, body) in replies {
            let (mut socket, _) = tokio::time::timeout(Duration::from_secs(8), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut request = vec![];
            loop {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0 && request.len() < 16384);
                request.extend_from_slice(&buf[..n]);
                let raw = String::from_utf8_lossy(&request);
                if let Some((head, body)) = raw.split_once("\r\n\r\n") {
                    let size = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|s| s.strip_prefix("content-length: ")?.parse::<usize>().ok())
                        .unwrap_or_default();
                    if body.len() >= size {
                        captured.push(raw.into_owned());
                        break;
                    }
                }
            }
            let bytes = body.to_string();
            let extra = if code == 302 {
                format!("Location: {url}/other\r\n")
            } else {
                String::new()
            };
            let response = format!(
                "HTTP/1.1 {code} Test\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bytes}",
                bytes.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
        captured
    });
    let tracker = Tracker {
        http: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap(),
        auth: url,
        trakt: url,
        anime: url,
    };
    (tracker, task)
}

fn device() -> Value {
    json!({"user_code":"ABCD-1234","device_code":"test_device","interval":1,"expires_in":120})
}
fn payload(s: &str) -> Value {
    serde_json::from_str(s.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[tokio::test]
async fn device_signin_refresh_and_one_matching_season() {
    let (api,task)=fixture(vec![
        (200,device()),(400,json!(null)),
        (200,json!({"access_token":"test_access","refresh_token":"test_refresh","created_at":1,"expires_in":86400})),
        (200,json!({"user":{"username":"Lou"}})),
        (200,json!({"access_token":"fresh_access","refresh_token":"fresh_refresh","expires_in":600})),
        (200,json!([{"show":{"title":"Night","ids":{"imdb":"tt0123456","trakt":72}}}])),
        (200,json!([{"show":{"ids":{"trakt":72}},"episode":{"season":2,"number":2}},
            {"show":{"ids":{"trakt":72}},"episode":{"season":1,"number":4}}])),
        (201,json!({"added":{"episodes":1,"movies":0}})),
    ]).await;
    let mut device = api.start("public_client").await.unwrap();
    assert_eq!(device.code(), "ABCD-1234");
    assert!(api.poll(&mut device).await.unwrap().is_none());
    tokio::time::sleep(Duration::from_millis(device.wait_ms())).await;
    assert!(api.poll(&mut device).await.unwrap().is_none());
    tokio::time::sleep(Duration::from_millis(device.wait_ms())).await;
    let account = api.poll(&mut device).await.unwrap().unwrap();
    assert_eq!(account.name(), "Lou");
    let account = api.refreshed(&account).await.unwrap().unwrap();
    assert!(api.refreshed(&account).await.unwrap().is_none());
    assert!(api.history(&account, "../test", None).await.is_err());
    let row = api.history(&account, "tt0123456", Some(2)).await.unwrap();
    assert_eq!(row.watched, [2].into());
    assert_eq!(
        api.add_history(&account, &row, &BTreeMap::from([(2, 500)]))
            .await,
        Err("watch_changed")
    );
    api.add_history(&account, &row, &BTreeMap::from([(1, 500)]))
        .await
        .unwrap();
    let log = task.await.unwrap();
    assert!(log.iter().all(|r| !r.contains("client_secret")));
    assert_eq!(
        payload(&log[1]),
        json!({"code":"test_device","client_id":"public_client"})
    );
    assert_eq!(payload(&log[4])["refresh_token"], "test_refresh");
    assert!(log[5].contains("/search/imdb/tt0123456?type=show "));
    assert!(log[6].contains("/sync/history/shows/72?"));
    assert!(log[6].contains("authorization: Bearer fresh_access"));
    assert_eq!(
        payload(&log[7]),
        json!({"shows":[{"ids":{"trakt":72},"seasons":[
        {"number":2,"episodes":[{"number":1,"watched_at":"1970-01-01T00:08:20Z"}]}]}]})
    );
}

#[tokio::test]
async fn polling_obeys_retry_and_denial() {
    for (status, err) in [(429, None), (418, Some(AUTH)), (410, Some("watch_expired"))] {
        let (api, task) = fixture(vec![
            (200, device()),
            (status, json!({"error":"private text"})),
        ])
        .await;
        let mut device = api.start("public_client").await.unwrap();
        tokio::time::sleep(Duration::from_millis(device.wait_ms())).await;
        assert_eq!(api.poll(&mut device).await.err(), err);
        if err.is_none() {
            assert!(device.wait_ms() > 5000);
            assert!(api.poll(&mut device).await.unwrap().is_none());
        }
        assert_eq!(task.await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn single_entry_writes_never_erase_rewatches_and_only_complete_at_the_end() {
    let media = |state: &str| {
        json!({"data":{"Media":{"id":15,"title":{"romaji":"Yoru"},"format":"TV","episodes":8,
        "mediaListEntry":{"progress":4,"status":state}}}})
    };
    let (api, task) = fixture(vec![
        (200, json!({"data":{"Viewer":{"id":22,"name":"Lou"}}})),
        (200, media("REPEATING")),
        (200, media("CURRENT")),
        (
            200,
            json!({"data":{"SaveMediaListEntry":{"status":"COMPLETED","progress":8}}}),
        ),
        (
            200,
            json!({"data":null,"errors":[{"message":"private diagnostics"}]}),
        ),
    ])
    .await;
    let account = api.ani_login("local_test_token").await.unwrap();
    assert_eq!(account.name(), "Lou");
    assert!(api.history(&account, "tt1234567", Some(1)).await.is_err());
    let blocked = api.anime(&account, 15, false).await.unwrap();
    assert!(api.advance(&account, &blocked, 8).await.is_err());
    let series = api.anime(&account, 15, false).await.unwrap();
    assert_eq!(series.title, "Yoru");
    assert!(api.advance(&account, &series, 4).await.is_err());
    assert!(api.advance(&account, &series, 9).await.is_err());
    api.advance(&account, &series, 8).await.unwrap();
    assert_eq!(api.advance(&account, &series, 7).await, Err(UNCERTAIN));
    let log = task.await.unwrap();
    assert_eq!(log.len(), 5);
    assert_eq!(
        payload(&log[3])["variables"],
        json!({"progress":8,"id":15,"status":"COMPLETED"})
    );
    assert_eq!(payload(&log[4])["variables"]["status"], "CURRENT");
    assert!(
        log.iter()
            .all(|r| r.contains("authorization: Bearer local_test_token"))
    );
}

#[tokio::test]
async fn no_redirect_or_credential_in_error_and_no_empty_list_after_rate_limit() {
    let (api, task) = fixture(vec![
        (302, json!(null)),
        (401, json!({"message":"test_secret"})),
        (429, json!(null)),
    ])
    .await;
    assert_eq!(api.ani_login("test_secret").await.err(), Some(INVALID));
    assert_eq!(api.ani_login("test_secret").await.err(), Some(AUTH));
    assert_eq!(api.ani_login("test_secret").await.err(), Some(RATE));
    assert!(!task.await.unwrap().iter().any(|r| r.contains("/other")));
}
