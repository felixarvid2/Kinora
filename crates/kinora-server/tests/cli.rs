//! The server's library commands, through the real binary, on files made
//! with ffmpeg: what a server running on its own (a Raspberry Pi) uses
//! instead of the desktop app. Skipped (with a message) without ffmpeg.

use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use kinora_core::{AppPaths, LibraryKind};
use kinora_db::{Database, ItemQuery};

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn clip(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=24:duration=2",
        ])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok, "ffmpeg could not make {}", path.display());
}

fn server(data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kinora-server"))
        .args(args)
        .arg("--data-dir")
        .arg(data)
        .env("RUST_LOG", "warn")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

async fn titles(data: &Path) -> Vec<String> {
    let db = Database::open(&AppPaths::at(data).database())
        .await
        .unwrap();
    let items = db
        .list_items(&ItemQuery {
            kinds: vec!["movie".into()],
            sort: kinora_db::ItemSort::Title,
            ..Default::default()
        })
        .await
        .unwrap();
    db.close().await;
    items
        .into_iter()
        .map(|i| format!("{} ({})", i.title, i.year.unwrap_or(0)))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_on_its_own_manages_and_scans_its_libraries() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipped: ffmpeg and ffprobe are needed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let movies = dir.path().join("media/Movies");
    clip(&movies.join("Harbour Lights (2019)/Harbour Lights (2019).mkv"));
    let movies_s = movies.to_str().unwrap();

    // Wrong input creates nothing.
    let bad_kind = server(
        &data,
        &["add-library", "Films", "--kind", "films", movies_s],
    );
    assert!(
        !bad_kind.status.success() && text(&bad_kind).contains("movies, tv"),
        "{}",
        text(&bad_kind)
    );
    let relative = server(
        &data,
        &["add-library", "Films", "--kind", "movies", "media/Movies"],
    );
    assert!(
        !relative.status.success() && text(&relative).contains("is not a folder"),
        "{}",
        text(&relative)
    );
    let share = server(
        &data,
        &[
            "add-library",
            "Films",
            "--kind",
            "movies",
            "smb://nas/media",
        ],
    );
    assert!(
        !share.status.success() && text(&share).contains("mount the share"),
        "{}",
        text(&share)
    );
    let none = server(&data, &["add-library", "Films", "--kind", "movies"]);
    assert!(!none.status.success(), "{}", text(&none));
    let listed = server(&data, &["list-libraries"]);
    assert!(
        listed.status.success() && text(&listed).trim().is_empty(),
        "{}",
        text(&listed)
    );

    // A library, scanned on request.
    let added = server(
        &data,
        &["add-library", "Films", "--kind", "movies", movies_s],
    );
    assert!(
        added.status.success() && text(&added).contains("created Films (movies, 1 folder)"),
        "{}",
        text(&added)
    );
    let scanned = server(&data, &["scan", "films", "--no-thumbnails"]);
    assert!(
        scanned.status.success() && text(&scanned).contains("Films: 1 added"),
        "{}",
        text(&scanned)
    );
    assert_eq!(titles(&data).await, ["Harbour Lights (2019)"]);
    let unknown = server(&data, &["scan", "Nope"]);
    assert!(
        !unknown.status.success() && text(&unknown).contains("no library named"),
        "{}",
        text(&unknown)
    );

    // A library on a share (as the desktop app adds them) is left alone,
    // rather than having its files marked missing.
    {
        let db = Database::open(&AppPaths::at(&data).database())
            .await
            .unwrap();
        let lib = db
            .create_library("On the NAS", LibraryKind::Tv)
            .await
            .unwrap();
        db.add_library_folder(lib.id, "smb://nas/media/tv")
            .await
            .unwrap();
        db.close().await;
    }
    let all = server(&data, &["scan", "--no-thumbnails"]);
    assert!(
        all.status.success()
            && text(&all).contains("Films: 0 added")
            && text(&all).contains("On the NAS: skipped"),
        "{}",
        text(&all)
    );
    let listed = text(&server(&data, &["list-libraries"]));
    assert!(
        listed.contains("Films  (movies)")
            && listed.contains("(on a share: scanned by the desktop app)"),
        "{listed}"
    );

    // Serving with --scan-every scans at start (and then on schedule).
    clip(&movies.join("Paper Satellites (2016)/Paper Satellites (2016).mkv"));
    let mut serving = Command::new(env!("CARGO_BIN_EXE_kinora-server"))
        .args([
            "serve",
            "--bind",
            "127.0.0.1:0",
            "--scan-every",
            "60",
            "--no-thumbnails",
            "--data-dir",
        ])
        .arg(&data)
        .env("RUST_LOG", "warn")
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut found = titles(&data).await;
    while found.len() < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(300)).await;
        found = titles(&data).await;
    }
    serving.kill().unwrap();
    let _ = serving.wait();
    assert_eq!(found, ["Harbour Lights (2019)", "Paper Satellites (2016)"]);

    // Matching needs --scan-every when serving, and a sane language tag.
    let lone = server(&data, &["serve", "--match"]);
    assert!(
        !lone.status.success() && text(&lone).contains("--match goes with --scan-every"),
        "{}",
        text(&lone)
    );
    let encoder = server(&data, &["serve", "--hw-encoder", "x264"]);
    assert!(
        !encoder.status.success() && text(&encoder).contains("--hw-encoder needs auto"),
        "{}",
        text(&encoder)
    );
    let from_env = Command::new(env!("CARGO_BIN_EXE_kinora-server"))
        .args(["list-users", "--data-dir"])
        .arg(&data)
        .env("KINORA_HW_ENCODER", "x264")
        .output()
        .unwrap();
    assert!(
        !from_env.status.success() && text(&from_env).contains("KINORA_HW_ENCODER=x264"),
        "{}",
        text(&from_env)
    );
    let tag = server(&data, &["match", "--language", "en US"]);
    assert!(
        !tag.status.success() && text(&tag).contains("language tag"),
        "{}",
        text(&tag)
    );

    // Removing a library leaves the files.
    let removed = server(&data, &["remove-library", "Films"]);
    assert!(removed.status.success(), "{}", text(&removed));
    assert!(titles(&data).await.is_empty());
    assert!(
        movies
            .join("Harbour Lights (2019)/Harbour Lights (2019).mkv")
            .is_file()
    );
}

/// The `--json` forms of `list-users` and `list-libraries`, for scripts. No
/// ffmpeg: nothing is scanned, so this runs everywhere.
#[tokio::test(flavor = "multi_thread")]
async fn the_list_commands_speak_json_for_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let films = dir.path().join("media/Films");
    std::fs::create_dir_all(&films).unwrap();
    AppPaths::at(&data).ensure().unwrap();
    {
        let db = Database::open(&AppPaths::at(&data).database())
            .await
            .unwrap();
        db.create_user(
            "Ada",
            &kinora_server::auth::hash_password("ada password").unwrap(),
            true,
        )
        .await
        .unwrap();
        db.close().await;
    }

    // With no libraries yet, a script still gets a JSON array, not no output.
    let empty = server(&data, &["list-libraries", "--json"]);
    assert!(empty.status.success(), "{}", text(&empty));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&empty.stdout).unwrap(),
        serde_json::json!([])
    );

    let users = server(&data, &["list-users", "--json"]);
    assert!(users.status.success(), "{}", text(&users));
    let users: serde_json::Value = serde_json::from_slice(&users.stdout).unwrap();
    let users = users.as_array().unwrap();
    assert_eq!(users.len(), 2, "{users:?}");
    let ada = users.iter().find(|u| u["name"] == "Ada").unwrap();
    assert!(ada["id"].is_i64() && ada["createdAt"].is_i64(), "{ada}");
    assert_eq!(ada["isAdmin"], true, "{ada}");
    assert_eq!(ada["hasPassword"], true, "{ada}");
    let local = users.iter().find(|u| u["name"] == "local").unwrap();
    assert_eq!(local["isAdmin"], true, "{local}");
    assert_eq!(local["hasPassword"], false, "{local}");

    // The table a person reads is unchanged.
    let table = text(&server(&data, &["list-users"]));
    assert!(
        table.contains("Ada  (administrator)")
            && table.contains("local  (administrator)  (cannot sign in)"),
        "{table}"
    );

    // A library's folder is the full path, and the kind is the one used.
    let added = server(
        &data,
        &[
            "add-library",
            "Films",
            "--kind",
            "movies",
            films.to_str().unwrap(),
        ],
    );
    assert!(added.status.success(), "{}", text(&added));
    let listed = server(&data, &["list-libraries", "--json"]);
    assert!(listed.status.success(), "{}", text(&listed));
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let listed = listed.as_array().unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
    let film_library = &listed[0];
    assert_eq!(film_library["name"], "Films");
    assert_eq!(film_library["kind"], "movies");
    assert_eq!(film_library["scannable"], true, "{film_library}");
    let full = kinora_core::paths::canonical(&films)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        film_library["folders"],
        serde_json::json!([full]),
        "{film_library}"
    );

    // A library with a folder on a share (as the desktop app adds them) says
    // that this server cannot scan it.
    {
        let db = Database::open(&AppPaths::at(&data).database())
            .await
            .unwrap();
        let lib = db
            .create_library("On the NAS", LibraryKind::Tv)
            .await
            .unwrap();
        db.add_library_folder(lib.id, "smb://nas/media/tv")
            .await
            .unwrap();
        db.close().await;
    }
    let listed = server(&data, &["list-libraries", "--json"]);
    assert!(listed.status.success(), "{}", text(&listed));
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let nas = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "On the NAS")
        .unwrap();
    assert_eq!(nas["kind"], "tv", "{nas}");
    assert_eq!(nas["scannable"], false, "{nas}");
    assert_eq!(
        nas["folders"],
        serde_json::json!(["smb://nas/media/tv"]),
        "{nas}"
    );

    // --json is only for those two commands.
    let refused = server(&data, &["scan", "--json"]);
    assert!(
        !refused.status.success()
            && text(&refused).contains("--json goes with list-users or list-libraries"),
        "{}",
        text(&refused)
    );
}

/// Online lookup through the real TVmaze (no key needed); opt-in, as it
/// depends on the network and a third-party service:
/// `cargo test -p kinora-server --test cli -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn match_finds_a_show_on_tvmaze() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipped: ffmpeg and ffprobe are needed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let series = dir.path().join("Series");
    clip(&series.join("Breaking Bad/Season 01/Breaking.Bad.S01E01.mkv"));
    let added = server(
        &data,
        &[
            "add-library",
            "Series",
            "--kind",
            "tv",
            series.to_str().unwrap(),
        ],
    );
    assert!(added.status.success(), "{}", text(&added));
    assert!(server(&data, &["scan", "--no-thumbnails"]).status.success());
    let matched = server(&data, &["match"]);
    assert!(
        matched.status.success() && text(&matched).contains("Series: 1 matched"),
        "{}",
        text(&matched)
    );
    let db = Database::open(&AppPaths::at(&data).database())
        .await
        .unwrap();
    let shows = db
        .list_items(&ItemQuery {
            kinds: vec!["show".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(shows[0].title, "Breaking Bad");
    assert_eq!(shows[0].year, Some(2008));
    assert!(
        shows[0]
            .overview
            .as_deref()
            .is_some_and(|o| o.contains("Walter White"))
    );
    assert!(shows[0].poster.is_some(), "a poster was stored");
}

/// `systemctl stop` sends SIGTERM. A copy of library.db alone, made after
/// that, must have what was written while the server ran.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_service_puts_every_change_in_library_db() {
    use std::io::{BufRead, BufReader, Read};

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let films = dir.path().join("Films");
    std::fs::create_dir_all(&films).unwrap();
    let mut serving = Command::new(env!("CARGO_BIN_EXE_kinora-server"))
        .args(["serve", "--bind", "127.0.0.1:0", "--data-dir"])
        .arg(&data)
        .env("RUST_LOG", "info")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut log = BufReader::new(serving.stderr.take().unwrap());
    let mut line = String::new();
    while !line.contains("listening on") {
        line.clear();
        assert!(log.read_line(&mut line).unwrap() > 0, "it did not start");
    }

    let added = server(
        &data,
        &[
            "add-library",
            "Films",
            "--kind",
            "movies",
            films.to_str().unwrap(),
        ],
    );
    assert!(added.status.success(), "{}", text(&added));
    let database = AppPaths::at(&data).database();
    let wal = data.join("library.db-wal");
    assert!(
        std::fs::metadata(&wal).unwrap().len() > 0,
        "nothing to lose, so this would prove nothing"
    );

    let sent = Command::new("kill")
        .args(["-TERM", &serving.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let asked = Instant::now();
    let status = loop {
        if let Some(status) = serving.try_wait().unwrap() {
            break status;
        }
        if asked.elapsed() > Duration::from_secs(20) {
            serving.kill().unwrap();
            panic!("it did not stop");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut rest = String::new();
    log.read_to_string(&mut rest).unwrap();
    assert!(status.success(), "{status}: {rest}");
    assert!(!wal.exists(), "changes left outside library.db: {rest}");

    let copy = dir.path().join("copy.db");
    std::fs::copy(&database, &copy).unwrap();
    let db = Database::open(&copy).await.unwrap();
    let names: Vec<_> = db
        .list_libraries()
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.name)
        .collect();
    db.close().await;
    assert_eq!(names, ["Films"]);
}
