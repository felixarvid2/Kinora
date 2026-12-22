//! What direct play answers to every kind of `Range` header. The local-file
//! test and the share test run the same table, so both paths agree.

use reqwest::{Client, StatusCode};

use Answer::*;

enum Answer {
    /// 200: the header was ignored.
    Whole,
    /// 206 with these bytes.
    Part(std::ops::Range<usize>),
    /// 416.
    Nothing,
}

/// Ask `url` for each range and compare with `file`, its whole content.
pub async fn check(http: &Client, url: &str, token: &str, file: &[u8]) {
    let size = file.len();
    assert!(size > 2000, "the table needs a larger file");
    let huge = "99999999999999999999999999";
    let table: Vec<(Option<String>, Answer)> = vec![
        (None, Whole),
        // Open, closed and suffix ranges.
        (Some("bytes=0-".into()), Part(0..size)),
        (Some("bytes=1000-".into()), Part(1000..size)),
        (Some("bytes=1000-1999".into()), Part(1000..2000)),
        (Some("bytes=0-0".into()), Part(0..1)),
        (Some("bytes=-500".into()), Part(size - 500..size)),
        (Some(format!("bytes={}-", size - 1)), Part(size - 1..size)),
        // Past the end: the end is cut, a start there is not satisfiable.
        (Some(format!("bytes=1000-{}", size + 10)), Part(1000..size)),
        (Some(format!("bytes=-{}", size + 10)), Part(0..size)),
        (Some(format!("bytes={size}-")), Nothing),
        (Some(format!("bytes={}-{}", size + 5, size + 9)), Nothing),
        (Some("bytes=-0".into()), Nothing),
        // Numbers that do not fit in 64 bits.
        (Some(format!("bytes=1000-{huge}")), Part(1000..size)),
        (Some(format!("bytes=-{huge}")), Part(0..size)),
        (Some(format!("bytes={huge}-")), Nothing),
        (Some(format!("bytes={}-", u64::MAX)), Nothing),
        // Spaces and capitals are allowed.
        (Some("Bytes = 5 - 9".into()), Part(5..10)),
        // Not a range of bytes, or several: the whole file.
        (Some("bytes=0-9,20-29".into()), Whole),
        (Some("bytes=20-10".into()), Whole),
        (Some("bytes=".into()), Whole),
        (Some("bytes=-".into()), Whole),
        (Some("bytes=a-b".into()), Whole),
        (Some("bytes=+5-9".into()), Whole),
        (Some("bytes=5".into()), Whole),
        (Some("items=0-9".into()), Whole),
        (Some("5-9".into()), Whole),
    ];
    for (range, expected) in table {
        let mut request = http.get(url).bearer_auth(token);
        if let Some(range) = &range {
            request = request.header("range", range);
        }
        let r = request.send().await.unwrap();
        let label = range.as_deref().unwrap_or("no header");
        assert_eq!(r.headers()["accept-ranges"], "bytes", "{label}");
        let content_range = r
            .headers()
            .get("content-range")
            .map(|v| v.to_str().unwrap().to_string());
        let status = r.status();
        let (code, wanted, bytes) = match expected {
            Whole => (StatusCode::OK, None, 0..size),
            Part(b) => (
                StatusCode::PARTIAL_CONTENT,
                Some(format!("bytes {}-{}/{size}", b.start, b.end - 1)),
                b,
            ),
            Nothing => (
                StatusCode::RANGE_NOT_SATISFIABLE,
                Some(format!("bytes */{size}")),
                0..0,
            ),
        };
        assert_eq!(status, code, "{label}");
        assert_eq!(content_range, wanted, "{label}");
        assert_eq!(r.content_length(), Some(bytes.len() as u64), "{label}");
        assert!(
            r.bytes().await.unwrap() == file[bytes],
            "{label}: wrong bytes"
        );
    }
}
