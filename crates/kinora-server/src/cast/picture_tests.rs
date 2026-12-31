//! Exercise the real receiver URLs, decoder, subtitle compositor and encoder.
//! Generate a white rectangle in a PGS stream twice the video's resolution.
use super::*;
use std::process::Command;

fn pictures() -> Vec<u8> {
    let mut sup = Vec::new();
    let mut segment = |ms: u32, kind: u8, data: &[u8]| {
        sup.extend(b"PG");
        sup.extend((ms * 90).to_be_bytes());
        sup.extend([0, 0, 0, 0, kind]);
        sup.extend((data.len() as u16).to_be_bytes());
        sup.extend(data);
    };
    for (n, start) in [(0, 0), (2, 11000)] {
        let header = [
            2, 128, 1, 104, 16, 0, n, 128, 0, 0, 1, 0, 0, 0, 0, 0, 160, 0, 240,
        ];
        segment(start, 0x16, &header);
        segment(start, 0x17, &[1, 0, 0, 160, 0, 240, 1, 64, 0, 60]);
        segment(
            start,
            0x14,
            &[0, 0, 1, 235, 128, 128, 255, 255, 16, 128, 128, 0],
        );
        // 320 opaque pixels and an end-of-row marker, repeated 60 times.
        let mut object = vec![0, 0, 0, 192, 0, 1, 108, 1, 64, 0, 60];
        object.extend([0, 193, 64, 1, 0, 0].repeat(60));
        segment(start, 0x15, &object);
        segment(start, 0x80, &[]);
        segment(
            start + 2500,
            0x16,
            &[2, 128, 1, 104, 16, 0, n + 1, 0, 0, 0, 0],
        );
        segment(start + 2500, 0x80, &[]);
    }
    sup
}

fn target(delay: i64) -> Target {
    serde_json::from_value(json!({
        "receiver": "127.0.0.1", "durationMs": 24000, "audio": 1,
        "subtitle": 2, "delayMs":delay, "burnIn":true
    }))
    .unwrap()
}

#[test]
fn pictures_need_a_bounded_embedded_track() {
    assert!(validate(&target(10001)).is_err());
    assert!(validate(&target(-10000)).is_ok());
    let mut t = target(0);
    t.external = Some(Arc::new(vec![]));
    assert!(validate(&t).is_err());
    t.external = None;
    t.subtitle = None;
    assert!(validate(&t).is_err());
    let plain: Target = serde_json::from_value(json!({
        "receiver": "127.0.0.1", "durationMs": 4000, "subtitle": 2,
    }))
    .unwrap();
    assert!(!plain.burn_in);
}

#[tokio::test]
async fn pgs_is_visible_at_the_saved_time_across_segments_without_a_webvtt_track() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("film.mkv");
    let sup = dir.path().join("picture.sup");
    std::fs::write(&sup, pictures()).unwrap();
    let Ok(result) = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=320x180:r=10:d=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=24",
            "-itsoffset",
            "3",
            "-i",
        ])
        .arg(sup)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:s",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "20",
            "-c:a",
            "aac",
            "-c:s",
            "copy",
        ])
        .arg(&file)
        .status()
    else {
        eprintln!("FFmpeg missing");
        return;
    };
    assert!(result.success());
    let reader = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/private.bin", reader.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(
            reader,
            Router::new().route_service("/private.bin", ServeFile::new(file)),
        )
        .await
        .unwrap();
    });
    let paths = AppPaths::at(dir.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open_in_memory().await.unwrap();
    let user = db.create_user("test", "unused", false).await.unwrap();
    let owner = auth::token_hash(&auth::new_token());
    db.create_session(user.id, &owner, None, 3600)
        .await
        .unwrap();
    let state = Arc::new(AppState::new(db.clone(), paths, 1));
    for delay in [500, -500] {
        let session = Session {
            db: db.for_user(user.id),
            user: user.clone(),
            token_hash: owner.clone(),
        };
        let grant = register(
            &state,
            session,
            target(delay),
            Input::TestReader(url.clone()),
            180,
            Some("sv".into()),
            None,
        )
        .unwrap();
        let key = grant.0["key"].as_str().unwrap();
        let get = async |name: &str| {
            media(
                State(state.clone()),
                ConnectInfo("127.0.0.1:1234".parse().unwrap()),
                UrlPath((key.to_owned(), name.to_owned())),
            )
            .await
        };
        for missing in ["text.m3u8", "text-3.vtt", "captions.vtt"] {
            assert!(get(missing).await.is_err());
        }
        let manifest = get("master.m3u8").await.unwrap();
        let list = axum::body::to_bytes(manifest.into_body(), 8192)
            .await
            .unwrap();
        assert!(!String::from_utf8_lossy(&list).contains("SUBTITLES"));
        // Seek straight into an active cue. Request the previous segment at
        // another quality, and then one after all subtitles have cleared.
        for (index, quality) in [(4, "high"), (3, "low"), (5, "low"), (1, "high"), (0, "low")] {
            let name = format!("{quality}-{index}.ts");
            let part = get(&name).await.unwrap();
            let bytes = axum::body::to_bytes(part.into_body(), 4 * 1024 * 1024)
                .await
                .unwrap();
            let ts = dir.path().join(&name);
            std::fs::write(&ts, bytes).unwrap();
            assert_continuous_clock(&ts, index);
            let decoded = Command::new("ffmpeg")
                .args(["-v", "error", "-nostdin", "-i"])
                .arg(&ts)
                .args([
                    "-vf",
                    "fps=4,crop=60:16:130:126,scale=1:1,format=gray",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ])
                .output()
                .unwrap();
            assert!(decoded.status.success());
            let pixels = &decoded.stdout;
            assert_eq!(pixels.len(), 16, "{name} delay {delay} {pixels:?}");
            for (n, value) in pixels.iter().enumerate() {
                let ms = index * 4000 + n as i64 * 250 + 125 - delay;
                let visible = (3000..5500).contains(&ms) || (14000..16500).contains(&ms);
                assert_eq!(
                    *value > 150,
                    visible,
                    "{name} at {ms} delay {delay} {pixels:?}"
                );
            }
        }
    }
}

// Each part, even after an out-of-order seek or a quality switch, must
// fit its own four-second interval. Traditional native HLS rejects overlap
// even if a more forgiving player remuxes the same bytes successfully.
fn assert_continuous_clock(ts: &Path, index: i64) {
    let packets = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-of",
            "json",
            "-show_packets",
            "-show_entries",
            "packet=stream_index,dts",
        ])
        .arg(ts)
        .output()
        .unwrap();
    assert!(packets.status.success());
    let data: serde_json::Value = serde_json::from_slice(&packets.stdout).unwrap();
    let start = index * 4 * 90000;
    for stream in [0, 1] {
        let times: Vec<i64> = data["packets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["stream_index"] == stream)
            .map(|p| p["dts"].as_i64().unwrap())
            .collect();
        assert!(times.len() > 20);
        assert!(times.windows(2).all(|p| p[0] < p[1]));
        assert!(
            (start..start + 9000).contains(&times[0]),
            "{ts:?} stream {stream} starts at {}",
            times[0]
        );
        assert!(
            times.last().unwrap() < &(start + 4 * 90000),
            "{ts:?} stream {stream} ends at {:?}",
            times.last()
        );
        if stream == 1 {
            // The AAC cutoff is relative to each part, including after a
            // seek. Keep audio through the last two 1024-sample frames.
            assert!(
                times.last().unwrap() >= &(start + 4 * 90000 - 2 * 1920),
                "{ts:?} audio truncated at {:?}",
                times.last()
            );
        }
    }
}
