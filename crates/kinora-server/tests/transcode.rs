//! HLS sessions with real ffmpeg on generated media: encoding down to a
//! smaller height, copying what already fits, ownership, stop and limits.
//! Skipped (with a message) when ffmpeg or ffprobe is missing.

use std::path::Path;
use std::sync::Arc;

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, FileRecord, ItemPlacement, StreamRecord};
use kinora_server::{AppState, auth};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

fn have(tool: &str) -> bool {
    std::process::Command::new(tool)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// (height, codec) of the first video stream of a file, via ffprobe.
fn video_of(path: &Path) -> (i64, String) {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=height,codec_name",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let s = &v["streams"][0];
    (
        s["height"].as_i64().unwrap_or(0),
        s["codec_name"].as_str().unwrap_or("").to_string(),
    )
}

/// When the first video frame of a media file is due, in seconds.
fn start_of(path: &Path) -> f64 {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=start_time",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    // MPEG-TS lists a stream once more per program: take the first line.
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .and_then(|l| l.trim().parse().ok())
        .unwrap_or(-1.0)
}

struct Fixture {
    base: String,
    http: Client,
    item: i64,
    state: Arc<AppState>,
    dir: tempfile::TempDir,
}

async fn start() -> Option<Fixture> {
    start_with(None).await
}

/// A server that encodes no taller than `cap` lines.
async fn start_with(cap: Option<u32>) -> Option<Fixture> {
    start_clip(cap, false).await
}

async fn start_clip(cap: Option<u32>, captions: bool) -> Option<Fixture> {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipped: ffmpeg and ffprobe are needed");
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::at(dir.path().join("data"));
    paths.ensure().unwrap();
    let db = Database::open(&paths.database()).await.unwrap();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    let file = media.join("Clip (2020).mkv");
    let mut ffmpeg = std::process::Command::new("ffmpeg");
    ffmpeg.args([
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=1280x720:rate=24:duration=10",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=10",
    ]);
    if captions {
        let sub = dir.path().join("test.srt");
        std::fs::write(
            &sub,
            "1
00:00:02,000 --> 00:00:05,000
Svensk text

",
        )
        .unwrap();
        ffmpeg.arg("-i").arg(sub).args(["-c:s", "srt"]);
    }
    let ok = ffmpeg
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "48",
            "-c:a",
            "aac",
            "-t",
            "10",
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success();
    assert!(ok, "ffmpeg made the clip");
    let lib = db
        .create_library("Films", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db
        .add_library_folder(lib, media.to_str().unwrap())
        .await
        .unwrap()
        .id;
    let file_id = db
        .upsert_file(&FileRecord {
            library_id: lib,
            folder_id: Some(folder),
            path: file.to_str().unwrap().into(),
            size_bytes: std::fs::metadata(&file).unwrap().len() as i64,
            modified_at: 1,
            kind: "video".into(),
            height: Some(720),
            streams: [
                StreamRecord {
                    stream_index: 0,
                    kind: "video".into(),
                    codec: Some("h264".into()),
                    profile: Some("High".into()),
                    width: Some(1280),
                    height: Some(720),
                    ..Default::default()
                },
                StreamRecord {
                    stream_index: 1,
                    kind: "audio".into(),
                    codec: Some("aac".into()),
                    ..Default::default()
                },
            ]
            .into_iter()
            .chain(captions.then(|| StreamRecord {
                stream_index: 2,
                kind: "subtitle".into(),
                codec: Some("subrip".into()),
                ..Default::default()
            }))
            .collect(),
            ..Default::default()
        })
        .await
        .unwrap();
    let item = db
        .place_file(
            lib,
            file_id,
            &ItemPlacement::Movie {
                title: "Clip".into(),
                year: Some(2020),
            },
        )
        .await
        .unwrap();
    db.create_user("Ada", &auth::hash_password("ada password").unwrap(), false)
        .await
        .unwrap();
    db.create_user("Bea", &auth::hash_password("bea password").unwrap(), false)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(AppState::new(db, paths, 3).with_max_transcode_height(cap));
    tokio::spawn(kinora_server::serve(
        state.clone(),
        listener,
        std::future::pending(),
    ));
    Some(Fixture {
        base,
        http: Client::builder().no_proxy().build().unwrap(),
        item,
        state,
        dir,
    })
}

impl Fixture {
    async fn token(&self, name: &str, password: &str) -> String {
        let r: Value = self
            .http
            .post(format!("{}/api/auth/login", self.base))
            .json(&json!({ "name": name, "password": password }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        r["token"].as_str().unwrap().to_string()
    }

    async fn transcode(&self, token: &str, body: Value) -> reqwest::Response {
        self.http
            .post(format!("{}/api/items/{}/transcode", self.base, self.item))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap()
    }

    async fn get(&self, token: &str, path: &str) -> reqwest::Response {
        self.http
            .get(format!("{}{path}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
    }

    /// Fetch the playlist and its first segment; returns the segment's
    /// (height, codec) and the playlist text.
    async fn first_segment(&self, token: &str, playlist: &str) -> ((i64, String), String) {
        let r = self.get(token, playlist).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()["content-type"], "application/vnd.apple.mpegurl");
        let text = r.text().await.unwrap();
        let seg = text
            .lines()
            .find(|l| l.ends_with(".ts"))
            .expect("a segment")
            .to_string();
        let base = playlist.rsplit_once('/').unwrap().0;
        let bytes = self
            .get(token, &format!("{base}/{seg}"))
            .await
            .bytes()
            .await
            .unwrap();
        let local = self.dir.path().join(&seg);
        std::fs::write(&local, &bytes).unwrap();
        (video_of(&local), text)
    }
}

#[tokio::test]
async fn a_small_server_encodes_no_taller_than_its_cap() {
    // As on a Raspberry Pi with --max-transcode-height 480.
    let Some(f) = start_with(Some(480)).await else {
        return;
    };
    let ada = f.token("Ada", "ada password").await;
    // A bitrate cap forces encoding: 720 lines become 480.
    let r = f.transcode(&ada, json!({ "maxVideoKbps": 1500 })).await;
    assert_eq!(r.status(), StatusCode::OK);
    let encoded: Value = r.json().await.unwrap();
    assert_eq!(
        encoded["plan"],
        json!({ "copyVideo": false, "copyAudio": true, "scaleTo": 480 })
    );
    let playlist = encoded["playlist"].as_str().unwrap().to_string();
    let ((height, codec), _) = f.first_segment(&ada, &playlist).await;
    assert_eq!((height, codec.as_str()), (480, "h264"));
    // H.264 the client can take as it is is still copied at 720.
    let r = f.transcode(&ada, json!({})).await;
    assert_eq!(r.status(), StatusCode::OK);
    let copied: Value = r.json().await.unwrap();
    assert_eq!(copied["plan"]["copyVideo"], json!(true));
    let playlist = copied["playlist"].as_str().unwrap().to_string();
    let ((height, _), _) = f.first_segment(&ada, &playlist).await;
    assert_eq!(height, 720);
}

#[tokio::test]
async fn hls_sessions_encode_copy_and_belong_to_their_user() {
    let Some(f) = start().await else { return };
    let ada = f.token("Ada", "ada password").await;
    let bea = f.token("Bea", "bea password").await;

    // Smaller than the source: encoded with libx264 and scaled, from 2 s
    // in, keeping the file's own timestamps.
    let r = f
        .transcode(&ada, json!({ "maxHeight": 360, "start": 2 }))
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    let small: Value = r.json().await.unwrap();
    assert_eq!(
        small["plan"],
        json!({ "copyVideo": false, "copyAudio": true, "scaleTo": 360 })
    );
    let playlist = small["playlist"].as_str().unwrap().to_string();
    let ((height, codec), text) = f.first_segment(&ada, &playlist).await;
    assert_eq!((height, codec.as_str()), (360, "h264"));
    let first = f.dir.path().join(
        text.lines()
            .find(|l| l.ends_with(".ts"))
            .expect("a segment"),
    );
    let start = start_of(&first);
    assert!(
        (start - 2.0).abs() < 0.1,
        "the first segment's video starts at {start}"
    );
    assert!(
        text.starts_with("#EXTM3U") && text.contains("#EXT-X-PLAYLIST-TYPE:EVENT"),
        "{text}"
    );

    // An HLS client (FFmpeg's, which mpv uses) follows the playlist with
    // the same header.
    // Run asynchronously: the server answers on this test's runtime.
    let out = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-headers",
            &format!("Authorization: Bearer {ada}\r\n"),
        ])
        .args([
            "-show_entries",
            "stream=codec_name,height",
            "-of",
            "csv=p=0",
        ])
        .arg(format!("{}{playlist}", f.base))
        .env("no_proxy", "*")
        .output()
        .await
        .unwrap();
    let probed = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && probed.contains("h264,360") && probed.contains("aac"),
        "{probed} {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Someone else's session is not found; neither are other files in it.
    assert_eq!(f.get(&bea, &playlist).await.status(), StatusCode::NOT_FOUND);
    let session = small["session"].as_str().unwrap();
    for bad in ["ffmpeg.log", "..%2Flibrary.db", "seg1.ts"] {
        assert_eq!(
            f.get(&ada, &format!("/api/transcode/{session}/{bad}"))
                .await
                .status(),
            StatusCode::NOT_FOUND,
            "{bad}"
        );
    }
    let anon = f
        .http
        .get(format!("{}{playlist}", f.base))
        .send()
        .await
        .unwrap();
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);

    // Already H.264 at 720p: copied, from a start offset.
    let r = f
        .transcode(&ada, json!({ "maxHeight": 1080, "start": 4 }))
        .await;
    let copy: Value = r.json().await.unwrap();
    assert_eq!(copy["plan"]["copyVideo"], true);
    assert_eq!(copy["start"], 4.0);
    let ((height, _), _) = f
        .first_segment(&ada, copy["playlist"].as_str().unwrap())
        .await;
    assert_eq!(height, 720);

    // Two sessions per account: a third is refused until one stops.
    let third = f.transcode(&ada, json!({})).await;
    assert_eq!(third.status(), StatusCode::SERVICE_UNAVAILABLE);
    let stop = f
        .http
        .delete(format!("{}/api/transcode/{session}", f.base))
        .bearer_auth(&bea)
        .send()
        .await
        .unwrap();
    assert_eq!(
        stop.status(),
        StatusCode::NOT_FOUND,
        "only the owner can stop it"
    );
    let stop = f
        .http
        .delete(format!("{}/api/transcode/{session}", f.base))
        .bearer_auth(&ada)
        .send()
        .await
        .unwrap();
    assert_eq!(stop.status(), StatusCode::NO_CONTENT);
    assert_eq!(f.get(&ada, &playlist).await.status(), StatusCode::NOT_FOUND);
    let folder = f.dir.path().join("data/cache/transcode").join(session);
    assert!(!folder.exists(), "the session's files are deleted");
    assert_eq!(f.transcode(&ada, json!({})).await.status(), StatusCode::OK);

    // Three in total on this server: Bea's first is refused now.
    assert_eq!(f.transcode(&bea, json!({})).await.status(), StatusCode::OK);
    assert_eq!(
        f.transcode(&bea, json!({})).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );

    // Idle sessions are ended.
    assert_eq!(f.state.transcoder.sessions().len(), 3);
    assert_eq!(f.state.transcoder.reap(std::time::Duration::ZERO).await, 3);
    assert!(f.state.transcoder.sessions().is_empty());

    for bad in [
        json!({ "maxHeight": 10 }),
        json!({ "maxHeight": 8000 }),
        json!({ "maxVideoKbps": 4_000_000_000u32 }),
        json!({ "maxVideoKbps": 5 }),
    ] {
        assert_eq!(
            f.transcode(&ada, bad.clone()).await.status(),
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    assert!(f.state.transcoder.sessions().is_empty());
}

/// Whether a process is still running.
fn alive(pid: u32) -> bool {
    let (program, args) = if cfg!(windows) {
        (
            "tasklist",
            vec!["/FI".into(), format!("PID eq {pid}"), "/NH".into()],
        )
    } else {
        (
            "ps",
            vec!["-o".into(), "stat=".into(), "-p".into(), pid.to_string()],
        )
    };
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    if cfg!(windows) {
        text.contains(&pid.to_string())
    } else {
        // A killed process nobody has waited for yet (Z) runs no more.
        !text.trim().is_empty() && !text.trim().starts_with('Z')
    }
}

/// Wait until `done`, for at most ten seconds.
async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("still not so after 10 s: {what}");
}

impl Fixture {
    /// Make the film twenty minutes long, so that ffmpeg is still encoding
    /// it when a test looks.
    fn lengthen(&self) {
        let film = self.dir.path().join("media/Clip (2020).mkv");
        let long = self.dir.path().join("long.mkv");
        let ok = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-stream_loop", "120", "-i"])
            .arg(&film)
            .args(["-c", "copy"])
            .arg(&long)
            .status()
            .unwrap()
            .success();
        assert!(ok, "ffmpeg made the long clip");
        std::fs::rename(&long, &film).unwrap();
    }

    fn sessions_folder(&self) -> std::path::PathBuf {
        self.dir.path().join("data/cache/transcode")
    }

    fn folders(&self) -> usize {
        std::fs::read_dir(self.sessions_folder()).map_or(0, |d| d.count())
    }

    /// Start encoding; returns the session and its running ffmpeg.
    async fn encoding(&self, token: &str) -> (String, u32) {
        let before = self.state.transcoder.processes();
        let r = self.transcode(token, json!({ "maxHeight": 360 })).await;
        assert_eq!(r.status(), StatusCode::OK);
        let session = r.json::<Value>().await.unwrap()["session"]
            .as_str()
            .unwrap()
            .to_string();
        let pid = self
            .state
            .transcoder
            .processes()
            .into_iter()
            .find(|p| !before.contains(p))
            .expect("ffmpeg is running");
        assert!(alive(pid), "ffmpeg is still encoding");
        assert!(self.sessions_folder().join(&session).exists());
        (session, pid)
    }
}

#[tokio::test]
async fn ffmpeg_and_its_folder_go_when_a_session_ends() {
    let Some(f) = start().await else { return };
    f.lengthen();
    let ada = f.token("Ada", "ada password").await;

    // The client stops it.
    let (session, pid) = f.encoding(&ada).await;
    let r = f
        .http
        .delete(format!("{}/api/transcode/{session}", f.base))
        .bearer_auth(&ada)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    assert!(!alive(pid), "ffmpeg outlived the session");
    assert_eq!(f.folders(), 0);

    // Nobody fetches from it. One that is in use stays.
    let idle = std::time::Duration::from_millis(1500);
    let (_, idle_pid) = f.encoding(&ada).await;
    let (used, used_pid) = f.encoding(&ada).await;
    tokio::time::sleep(idle + std::time::Duration::from_millis(200)).await;
    let playlist = format!("/api/transcode/{used}/index.m3u8");
    assert_eq!(f.get(&ada, &playlist).await.status(), StatusCode::OK);
    assert_eq!(f.state.transcoder.reap(idle).await, 1);
    assert!(!alive(idle_pid), "ffmpeg outlived the idle session");
    assert!(alive(used_pid), "a session in use was ended");
    assert_eq!(f.folders(), 1);
    assert_eq!(f.state.transcoder.reap(std::time::Duration::ZERO).await, 1);
    assert_eq!(f.folders(), 0);
}

#[tokio::test]
async fn a_client_that_hangs_up_while_waiting_leaves_nothing_running() {
    let Some(f) = start().await else { return };
    f.lengthen();
    let ada = f.token("Ada", "ada password").await;
    let request = f
        .http
        .post(format!("{}/api/items/{}/transcode", f.base, f.item))
        .bearer_auth(&ada)
        .json(&json!({ "maxHeight": 720, "maxVideoKbps": 20000 }))
        .send();
    let state = f.state.clone();
    // Hang up as soon as ffmpeg runs, before the first segment is there.
    tokio::select! {
        r = request => panic!("answered before it was cancelled: {:?}", r.map(|r| r.status())),
        () = async {
            while state.transcoder.processes().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        } => {}
    }
    until("no session is left", || {
        f.state.transcoder.sessions().is_empty()
    })
    .await;
    until("no folder is left", || f.folders() == 0).await;
}

#[tokio::test]
async fn one_account_cannot_get_more_sessions_by_asking_at_once() {
    let Some(f) = start().await else { return };
    f.lengthen();
    let ada = f.token("Ada", "ada password").await;
    let ask = || f.transcode(&ada, json!({ "maxHeight": 360 }));
    let (a, b, c, d, e) = tokio::join!(ask(), ask(), ask(), ask(), ask());
    let statuses = [a, b, c, d, e].map(|r| r.status());
    let ok = statuses.iter().filter(|s| **s == StatusCode::OK).count();
    assert_eq!(ok, kinora_server::transcode::PER_USER, "{statuses:?}");
    assert!(
        statuses
            .iter()
            .all(|s| [StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE].contains(s)),
        "{statuses:?}"
    );
    assert_eq!(f.state.transcoder.sessions().len(), ok);
    // What the refused ones started is gone too.
    assert_eq!(f.folders(), ok);
    assert_eq!(f.state.transcoder.processes().len(), ok);
}

#[tokio::test]
async fn stopping_the_server_stops_ffmpeg() {
    let Some(f) = start().await else { return };
    f.lengthen();
    // The same library behind a server this test can stop.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(kinora_server::serve(f.state.clone(), listener, async {
        let _ = stopped.await;
    }));
    let f = Fixture { base, ..f };
    let ada = f.token("Ada", "ada password").await;
    let (_, first) = f.encoding(&ada).await;
    let (_, second) = f.encoding(&ada).await;
    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
    assert!(
        !alive(first) && !alive(second),
        "ffmpeg outlived the server"
    );
    assert_eq!(f.folders(), 0);
    assert!(f.state.transcoder.sessions().is_empty());
}

/// A "film" in a library that is really a playlist naming another host:
/// the HLS demuxer is not allowed and ffmpeg may open local files only, so
/// the other host is never asked.
#[tokio::test]
async fn a_playlist_file_cannot_make_ffmpeg_fetch_elsewhere() {
    use kinora_server::transcode::{Request, Source, Transcoder, plan};
    use std::sync::atomic::{AtomicUsize, Ordering};
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("skipped: ffmpeg is needed");
        return;
    }
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = elsewhere.local_addr().unwrap();
    let contacted = Arc::new(AtomicUsize::new(0));
    {
        let contacted = contacted.clone();
        tokio::spawn(async move {
            while let Ok((_s, _)) = elsewhere.accept().await {
                contacted.fetch_add(1, Ordering::SeqCst);
            }
        });
    }
    let dir = tempfile::tempdir().unwrap();
    // Named .m3u8: FFmpeg detects playlists by name too, and a newer one
    // already refuses a playlist named like a film.
    let film = dir.path().join("Film.m3u8");
    std::fs::write(
        &film,
        format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nhttp://{addr}/steal.ts\n#EXT-X-ENDLIST\n"
        ),
    )
    .unwrap();
    let t = Transcoder::new(
        dir.path().join("transcode"),
        kinora_media::tool_path("ffmpeg"),
        1,
    );
    let req = Request::default();
    let result = t
        .start(1, 1, &film, &plan(&Source::default(), &req), &req, None)
        .await;
    assert!(result.is_err(), "{result:?}");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(
        contacted.load(Ordering::SeqCst),
        0,
        "ffmpeg fetched another host"
    );
}

#[tokio::test]
async fn a_failing_hardware_encoder_falls_back_to_libx264() {
    use kinora_server::hwenc::Encoder;
    let Some(f) = start().await else { return };
    // As when the trial passed but the device then fails (or vanishes).
    f.state
        .transcoder
        .set_encoder(Encoder::Vaapi("/nonexistent/renderD128".into()));
    let ada = f.token("Ada", "ada password").await;
    let r = f.transcode(&ada, json!({ "maxHeight": 360 })).await;
    assert_eq!(r.status(), StatusCode::OK);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["plan"]["copyVideo"], json!(false));
    let playlist = body["playlist"].as_str().unwrap().to_string();
    let ((height, codec), _) = f.first_segment(&ada, &playlist).await;
    assert_eq!((height, codec.as_str()), (360, "h264"));
    // And the server keeps to libx264.
    assert_eq!(f.state.transcoder.encoder(), Encoder::Software);
}

#[tokio::test]
async fn hardware_encoders_are_used_only_after_a_trial() {
    use kinora_server::hwenc::{self, Choice, Encoder};
    if !have("ffmpeg") {
        eprintln!("skipped: ffmpeg is needed");
        return;
    }
    let ffmpeg = Path::new("ffmpeg");
    hwenc::trial(ffmpeg, &Encoder::Software)
        .await
        .expect("libx264 passes the trial");
    let missing = Encoder::Vaapi("/nonexistent/renderD128".into());
    assert!(hwenc::trial(ffmpeg, &missing).await.is_err());
    assert_eq!(
        hwenc::choose(ffmpeg, &Choice::Only(missing)).await.0,
        Encoder::Software
    );
    assert_eq!(
        hwenc::choose(ffmpeg, &Choice::None).await,
        (Encoder::Software, Vec::new())
    );
    // Whatever `auto` picks on this machine has passed the trial, and
    // every hardware encoder it passed over says why.
    let (picked, notes) = hwenc::choose(ffmpeg, &Choice::Auto).await;
    eprintln!("auto picked {} ({notes:?})", picked.codec());
    assert!(hwenc::trial(ffmpeg, &picked).await.is_ok());
    if !picked.is_hardware() {
        assert!(notes.iter().all(|n| n.contains(": ")), "{notes:?}");
    }
}

/// A real hardware encoder, on a machine that has one: set
/// KINORA_TEST_HW_ENCODER to what `--hw-encoder` takes (videotoolbox on a
/// Mac, vaapi on Linux with Intel or AMD graphics, v4l2m2m on a Raspberry
/// Pi 4). It must pass the trial and make a stream without falling back.
#[tokio::test]
async fn a_hardware_encoder_makes_a_stream() {
    use kinora_server::hwenc::{self, Choice};
    let Ok(kind) = std::env::var("KINORA_TEST_HW_ENCODER") else {
        eprintln!("skipped: set KINORA_TEST_HW_ENCODER to test a hardware encoder");
        return;
    };
    let choice = Choice::parse(&kind).expect("a --hw-encoder value");
    let Some(f) = start().await else { return };
    let (encoder, notes) = hwenc::choose(f.state.transcoder.ffmpeg(), &choice).await;
    assert!(encoder.is_hardware(), "{kind} was not usable: {notes:?}");
    f.state.transcoder.set_encoder(encoder.clone());
    let ada = f.token("Ada", "ada password").await;
    let r = f
        .transcode(&ada, json!({ "maxHeight": 360, "maxVideoKbps": 1200 }))
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["plan"]["copyVideo"], json!(false));
    let playlist = body["playlist"].as_str().unwrap().to_string();
    let ((height, codec), _) = f.first_segment(&ada, &playlist).await;
    assert_eq!((height, codec.as_str()), (360, "h264"));
    assert_eq!(
        f.state.transcoder.encoder(),
        encoder,
        "it fell back to libx264"
    );
    eprintln!("{} made a 360-line H.264 stream", encoder.codec());
}

#[tokio::test]
async fn receiver_switches_server_quality_and_loses_access_on_revocation() {
    let Some(f) = start().await else { return };
    let token = f.token("Ada", "ada password").await;
    let grant = async |ip: &str| {
        let reply = f
            .http
            .post(format!("{}/api/items/{}/cast", f.base, f.item))
            .bearer_auth(&token)
            .json(&json!({"receiver":ip,"durationMs":10000,"audio":1}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        let key = reply["key"].as_str().unwrap();
        assert_ne!(key, token);
        format!("{}/api/cast/{key}", f.base)
    };
    let wrong = grant("192.168.10.11").await;
    assert_eq!(
        f.http
            .get(format!("{wrong}/master.m3u8"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let expired = grant("127.0.0.1").await;
    let begin = std::time::Instant::now();
    let base = grant("127.0.0.1").await;
    assert_eq!(
        f.http
            .get(format!("{expired}/low-0.ts"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let get = async |file: &str| f.http.get(format!("{base}/{file}")).send().await.unwrap();
    let response = get("master.m3u8").await;
    assert_eq!(response.headers()["access-control-allow-origin"], "*");
    let master = response.text().await.unwrap();
    assert!(!master.contains(&token));
    let variants: Vec<_> = master
        .lines()
        .filter(|l| l.starts_with("#EXT-X-STREAM-INF"))
        .zip(master.lines().filter(|l| l.ends_with(".m3u8")))
        .map(|(tag, file)| {
            (
                tag.split("BANDWIDTH=")
                    .nth(1)
                    .unwrap()
                    .parse::<u64>()
                    .unwrap(),
                file,
            )
        })
        .collect();
    assert_eq!(variants.len(), 2);
    let mut buffer = 0.0_f64;
    let mut stalls = 0.0_f64;
    let mut startup = 0.0;
    let mut bytes = Vec::new();
    for (i, (capacity, height)) in [(10_000_000, 720), (2_000_000, 480), (10_000_000, 720)]
        .into_iter()
        .enumerate()
    {
        // Simulated receiver chooses the highest advertised bitrate with
        // 20% headroom using the current link estimate.
        let (_, file) = variants
            .iter()
            .filter(|(rate, _)| *rate <= capacity * 8 / 10)
            .max()
            .unwrap();
        let before = std::time::Instant::now();
        let list = get(file).await.text().await.unwrap();
        assert!(list.ends_with("#EXT-X-ENDLIST\n") && list.contains("#EXTINF:2.000,"));
        let part = list.lines().filter(|l| l.ends_with(".ts")).nth(i).unwrap();
        let segment = get(part)
            .await
            .error_for_status()
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let transfer = 8. * segment.len() as f64 / capacity as f64;
        if i == 0 {
            startup = begin.elapsed().as_secs_f64() + transfer;
        } else {
            let time = before.elapsed().as_secs_f64() + transfer;
            stalls += (time - buffer).max(0.);
            buffer = (buffer - time).max(0.);
        }
        buffer += if i == 2 { 2. } else { 4. };
        let path = f.dir.path().join(part);
        std::fs::write(&path, &segment).unwrap();
        assert_eq!(video_of(&path), (height, "h264".into()));
        assert!((start_of(&path) - i as f64 * 4.).abs() < 0.2);
        bytes.extend_from_slice(&segment);
    }
    eprintln!(
        "Server VOD startup {startup:.3} s, simulated stalls {stalls:.3} s, bytes {}",
        bytes.len()
    );
    if let Some(dir) = std::env::var_os("KINORA_CAST_BENCH") {
        let dir = Path::new(&dir);
        std::fs::copy(
            f.dir.path().join("media/Clip (2020).mkv"),
            dir.join("input.mkv"),
        )
        .unwrap();
        std::fs::write(dir.join("server.ts"), bytes).unwrap();
        for part in ["high-0.ts", "low-1.ts", "high-2.ts"] {
            std::fs::copy(f.dir.path().join(part), dir.join(part)).unwrap();
        }
    }
    assert_eq!(get("high-3.ts").await.status(), StatusCode::NOT_FOUND);
    assert_eq!(get("captions.vtt").await.status(), StatusCode::NOT_FOUND);
    f.state
        .db
        .delete_session(&auth::token_hash(&token))
        .await
        .unwrap();
    assert_eq!(get("master.m3u8").await.status(), StatusCode::NOT_FOUND);
    assert_eq!(get("low-1.ts").await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn server_cast_exports_the_selected_text_with_delay_and_only_owner_can_end_it() {
    let Some(f) = start_clip(None, true).await else {
        return;
    };
    let token = f.token("Ada", "ada password").await;
    let other = f.token("Bea", "bea password").await;
    let reply: Value = f
        .http
        .post(format!("{}/api/items/{}/cast", f.base, f.item))
        .bearer_auth(&token)
        .json(&json!({"receiver":"127.0.0.1","durationMs":10000,
            "subtitle":2,"delayMs":750}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let grant = format!("{}/api/cast/{}", f.base, reply["key"].as_str().unwrap());
    assert_eq!(
        f.http
            .delete(&grant)
            .bearer_auth(other)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let url = format!("{grant}/captions.vtt");
    let vtt = f
        .http
        .get(&url)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    // The test muxer can add 23 ms of AAC priming.
    assert!(
        vtt.starts_with("WEBVTT") && vtt.contains("00:02.7") && vtt.contains("Svensk text"),
        "{vtt}"
    );
    f.http
        .delete(&grant)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(
        f.http.get(url).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
}
