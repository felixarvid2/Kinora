//! `kinora-server`: run the media server, or manage its accounts.

use std::io::BufRead;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, bail};
use kinora_core::AppPaths;
use kinora_db::Database;
use kinora_server::{AppState, auth, check_bind, hwenc, libraries};

const USAGE: &str = "\
Usage:
  kinora-server [serve] [--bind ADDRESS:PORT] [--allow-lan] [--allow-host NAME]...
                [--max-transcodes N] [--max-transcode-height LINES] [--hw-encoder KIND]
                [--scan-every MINUTES [--match]] [--language TAG] [--allow-torrent-cast]
                [--backup-every HOURS] [--backup-dir PATH] [--keep-backups N]
  kinora-server add-user NAME [--admin] [--password-stdin]
  kinora-server set-password NAME [--password-stdin]
  kinora-server delete-user NAME
  kinora-server list-users [--json]
  kinora-server backup [--backup-dir PATH] [--keep-backups N]
  kinora-server add-library NAME --kind KIND FOLDER...
  kinora-server remove-library NAME
  kinora-server list-libraries [--json]
  kinora-server scan [NAME] [--no-thumbnails]
  kinora-server match [NAME] [--retry] [--language TAG]

--allow-torrent-cast lets signed-in clients play public torrents through
the server. Peers can see the server IP. Disabled by default.

--max-transcode-height caps the picture height of streams the server has to
encode (720 suits a Raspberry Pi); files it can send as they are, or copy
into the stream, are not affected.

--hw-encoder encodes with the graphics hardware instead of the processor:
auto (try what this system may have), vaapi (Intel and AMD on Linux; or
vaapi:/dev/dri/renderDN for another device), v4l2m2m (Raspberry Pi 4),
nvenc (NVIDIA), qsv (Intel Quick Sync), videotoolbox (Mac), or none (the
default: libx264). KINORA_HW_ENCODER sets the same when the option is not
given. The server tries the encoder once at start and uses libx264 when it
fails, and also falls back to libx264 if it later fails a stream.

Libraries (for a server that runs on its own, such as on a Raspberry Pi):
  KIND is movies, tv, anime, music, home_videos or other. Folders must be
  local: mount a share (for example in /etc/fstab) and add its mount point.
  `scan` scans one library, or all of them, now; `serve --scan-every 60`
  scans every hour while serving (and once at start). Libraries with folders
  on shares added by the desktop app are left to the desktop app.
  `match` looks up titles, descriptions and posters online for items that
  have none (TVmaze for shows, MusicBrainz for music, TMDB for films with
  a key in the KINORA_TMDB_API_KEY environment variable); `--retry` tries
  items that found nothing before again. `serve --scan-every N --match`
  does it after every scan. TAG is the metadata language (default en-US).

  `list-users --json` and `list-libraries --json` print a JSON array for a
  script instead of the lines above: users have id, name, isAdmin, createdAt
  and hasPassword; libraries have id, name, kind, folders (the full paths)
  and scannable (false when a folder is on a share, which only the desktop
  app scans).

Options for every command:
  --data-dir DIR   the Kinora data folder (default: KINORA_DATA_DIR, else the
                   desktop app's own folder, so both share one library)

The server listens on 127.0.0.1:8686 by default, reachable from this computer
only. To listen on the local network, create an administrator first and pass
--allow-lan with --bind 0.0.0.0:8686 (or a LAN address). Never forward the port
to the internet: the server does not speak HTTPS.

Requests must name the server by an IP address, localhost, a name without
dots (\"nas\") or a name ending in .local, .home.arpa, .lan or .internal;
other names (which a web page could point at the server) need --allow-host.";

const DEFAULT_BIND: &str = "127.0.0.1:8686";

struct Args {
    command: String,
    name: Option<String>,
    bind: String,
    allow_lan: bool,
    torrent_cast: bool,
    admin: bool,
    password_stdin: bool,
    data_dir: Option<String>,
    max_transcodes: usize,
    allowed_hosts: Vec<String>,
    /// Arguments after the command's first (more folders for add-library).
    rest: Vec<String>,
    kind: Option<String>,
    scan_every: Option<u64>,
    backup_hours: Option<u64>,
    backup_dir: Option<std::path::PathBuf>,
    keep_backups: usize,
    thumbnails: bool,
    max_transcode_height: Option<u32>,
    match_after_scan: bool,
    retry: bool,
    language: String,
    hw_encoder: hwenc::Choice,
    json: bool,
}

fn parse_args() -> anyhow::Result<Args> {
    let mut args = Args {
        command: "serve".into(),
        name: None,
        bind: DEFAULT_BIND.into(),
        allow_lan: false,
        torrent_cast: false,
        admin: false,
        password_stdin: false,
        data_dir: None,
        max_transcodes: 3,
        allowed_hosts: Vec::new(),
        rest: Vec::new(),
        kind: None,
        scan_every: None,
        backup_hours: None,
        backup_dir: None,
        keep_backups: 7,
        thumbnails: true,
        max_transcode_height: None,
        match_after_scan: false,
        retry: false,
        language: "en-US".into(),
        json: false,
        hw_encoder: match std::env::var("KINORA_HW_ENCODER") {
            Ok(k) if !k.is_empty() => hwenc::Choice::parse(&k)
                .with_context(|| format!("KINORA_HW_ENCODER={k} is not a --hw-encoder value"))?,
            _ => hwenc::Choice::None,
        },
    };
    let mut positional = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bind" => args.bind = it.next().context("--bind needs ADDRESS:PORT")?,
            "--data-dir" => args.data_dir = Some(it.next().context("--data-dir needs a folder")?),
            "--allow-torrent-cast" => args.torrent_cast = true,
            "--allow-lan" => args.allow_lan = true,
            "--allow-host" => args
                .allowed_hosts
                .push(it.next().context("--allow-host needs a NAME")?),
            "--max-transcodes" => {
                args.max_transcodes = it
                    .next()
                    .and_then(|n| n.parse().ok())
                    .filter(|n| (1..=32).contains(n))
                    .context("--max-transcodes needs a number from 1 to 32")?
            }
            "--kind" => args.kind = Some(it.next().context("--kind needs a KIND")?),
            "--backup-every" => {
                args.backup_hours = Some(
                    it.next()
                        .and_then(|n| n.parse().ok())
                        .filter(|n| (1..=8760).contains(n))
                        .context("--backup-every needs hours from 1 to 8760")?,
                )
            }
            "--keep-backups" => {
                args.keep_backups = it
                    .next()
                    .and_then(|n| n.parse().ok())
                    .filter(|n| (1..=365).contains(n))
                    .context("--keep-backups needs a count from 1 to 365")?
            }
            "--backup-dir" => {
                args.backup_dir = Some(
                    it.next()
                        .filter(|v| !v.is_empty())
                        .context("--backup-dir needs a path")?
                        .into(),
                )
            }
            "--scan-every" => {
                args.scan_every = Some(
                    it.next()
                        .and_then(|n| n.parse().ok())
                        .filter(|n| (1..=10_080).contains(n))
                        .context("--scan-every needs a number of minutes from 1 to 10080")?,
                )
            }
            "--no-thumbnails" => args.thumbnails = false,
            "--match" => args.match_after_scan = true,
            "--retry" => args.retry = true,
            "--language" => {
                args.language = it
                    .next()
                    .filter(|l| {
                        !l.is_empty()
                            && l.len() <= 35
                            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    })
                    .context("--language needs a language tag such as en-US or sv-SE")?
            }
            "--max-transcode-height" => {
                args.max_transcode_height = Some(
                    it.next()
                        .and_then(|n| n.parse().ok())
                        .filter(|n| (144..=4320).contains(n))
                        .context(
                            "--max-transcode-height needs a number of lines from 144 to 4320",
                        )?,
                )
            }
            "--hw-encoder" => {
                args.hw_encoder = it.next().and_then(|k| hwenc::Choice::parse(&k)).context(
                    "--hw-encoder needs auto, none, vaapi, vaapi:/dev/dri/renderDN, v4l2m2m, \
                     nvenc, qsv or videotoolbox",
                )?
            }
            "--admin" => args.admin = true,
            "--password-stdin" => args.password_stdin = true,
            "--json" => args.json = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            s if s.starts_with('-') => bail!("unknown option {s}\n\n{USAGE}"),
            _ => positional.push(a),
        }
    }
    let mut positional = positional.into_iter();
    if let Some(c) = positional.next() {
        args.command = c;
    }
    args.name = positional.next();
    args.rest = positional.collect();
    if args.command != "add-library"
        && let Some(extra) = args.rest.first()
    {
        bail!("unexpected argument {extra}\n\n{USAGE}");
    }
    if args.json && !matches!(args.command.as_str(), "list-users" | "list-libraries") {
        bail!("--json goes with list-users or list-libraries\n\n{USAGE}");
    }
    Ok(args)
}

fn read_password(from_stdin: bool) -> anyhow::Result<String> {
    let password = if from_stdin {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        line.trim_end_matches(['\r', '\n']).to_string()
    } else {
        let first = rpassword::prompt_password("Password: ")?;
        let again = rpassword::prompt_password("Password again: ")?;
        if first != again {
            bail!("the passwords differ");
        }
        first
    };
    auth::check_new_password(&password).map_err(anyhow::Error::msg)?;
    Ok(password)
}

async fn hash(password: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || auth::hash_password(&password)).await?
}

/// A library as `list-libraries --json` prints it: its folders as paths,
/// and whether this server can scan it.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryJson {
    id: i64,
    name: String,
    kind: kinora_core::LibraryKind,
    folders: Vec<String>,
    scannable: bool,
}

async fn find_user(db: &Database, name: &str) -> anyhow::Result<kinora_db::User> {
    db.list_users()
        .await?
        .into_iter()
        .find(|u| u.name.eq_ignore_ascii_case(name))
        .with_context(|| format!("no user named {name:?}"))
}

/// Look up metadata for one library (by name) or all, and print or log
/// what happened. Returns false when something went wrong.
async fn match_and_report(
    db: &Database,
    paths: &AppPaths,
    name: Option<&str>,
    language: &str,
    retry: bool,
    print: bool,
) -> bool {
    let chosen = match name {
        Some(n) => libraries::find_library(db, n).await.map(|l| vec![l]),
        None => db.list_libraries().await.map_err(anyhow::Error::from),
    };
    let result = match chosen {
        Ok(chosen) => libraries::match_metadata(db, paths, &chosen, language, retry).await,
        Err(e) => Err(e),
    };
    match result {
        Ok(done) => {
            if print && std::env::var(libraries::TMDB_KEY_ENV).is_err() {
                println!(
                    "(films are looked up only with a TMDB key in {})",
                    libraries::TMDB_KEY_ENV
                );
            }
            for (name, r) in &done {
                let mut line = format!(
                    "{name}: {} matched, {} without a match, {} skipped, {} errors",
                    r.matched,
                    r.no_match,
                    r.skipped,
                    r.errors.len()
                );
                if let Some(why) = &r.stopped {
                    line.push_str(&format!(" (stopped: {why})"));
                }
                if print {
                    println!("{line}");
                    for (title, error) in r.errors.iter().take(20) {
                        println!("    {title}: {error}");
                    }
                } else {
                    tracing::info!("metadata for {line}");
                }
            }
            true
        }
        Err(e) => {
            if print {
                eprintln!("error: {e:#}");
            } else {
                tracing::warn!(error = %e, "metadata lookup failed");
            }
            false
        }
    }
}

/// Scan one library (by name) or all, and print or log what happened.
/// Returns false when something went wrong.
async fn scan_and_report(
    db: &Database,
    paths: &AppPaths,
    name: Option<&str>,
    thumbnails: bool,
    print: bool,
) -> bool {
    let chosen = match name {
        Some(n) => libraries::find_library(db, n).await.map(|l| vec![l]),
        None => db.list_libraries().await.map_err(anyhow::Error::from),
    };
    let result = match chosen {
        Ok(chosen) => libraries::scan(db, paths, &chosen, thumbnails).await,
        Err(e) => Err(e),
    };
    match result {
        Ok((done, skipped)) => {
            for (name, r) in &done {
                let line = format!(
                    "{name}: {} added, {} updated, {} unchanged, {} missing, {} unreadable ({} ms)",
                    r.added,
                    r.updated,
                    r.unchanged,
                    r.missing,
                    r.errors.len(),
                    r.duration_ms
                );
                if print {
                    println!("{line}");
                    for (path, error) in r.errors.iter().take(20) {
                        println!("    {path}: {error}");
                    }
                } else {
                    tracing::info!("scanned {line}");
                }
            }
            for name in &skipped {
                let line = format!("{name}: skipped, it has folders on a share");
                if print {
                    println!("{line}");
                } else {
                    tracing::info!("{line}");
                }
            }
            true
        }
        Err(e) => {
            if print {
                eprintln!("error: {e:#}");
            } else {
                tracing::warn!(error = %e, "scan failed");
            }
            false
        }
    }
}

/// Resolves when the server is asked to stop: Ctrl+C, or SIGTERM from
/// systemd. The signals are caught from this call on. Unhandled, SIGTERM
/// ends the process before the database is closed, and the latest changes
/// stay behind in `library.db-wal`.
#[cfg(unix)]
fn stop_signal() -> std::io::Result<impl Future<Output = ()> + Send + 'static> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

#[cfg(not(unix))]
fn stop_signal() -> std::io::Result<impl Future<Output = ()> + Send + 'static> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args = parse_args()?;
    let paths = match &args.data_dir {
        Some(d) => AppPaths::at(d),
        None => AppPaths::discover()?,
    };
    paths.ensure()?;
    let db = Database::open(&paths.database())
        .await
        .with_context(|| format!("cannot open {}", paths.database().display()))?;

    match args.command.as_str() {
        "serve" => {
            let addr: SocketAddr = args
                .bind
                .parse()
                .with_context(|| format!("{:?} is not ADDRESS:PORT", args.bind))?;
            check_bind(
                addr.ip(),
                args.allow_lan,
                db.has_admin_with_password().await?,
            )
            .map_err(anyhow::Error::msg)?;
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("cannot listen on {addr}"))?;
            let stop = stop_signal().context("cannot listen for the signals to stop")?;
            let local = listener.local_addr()?;
            if local.ip().is_loopback() {
                tracing::info!("listening on http://{local} (this computer only)");
            } else {
                tracing::warn!(
                    "listening on http://{local}, reachable from the local network. Traffic is not encrypted; do not forward this port to the internet."
                );
            }
            if args.match_after_scan && args.scan_every.is_none() {
                bail!("--match goes with --scan-every");
            }
            if let Some(minutes) = args.scan_every {
                let (db, paths, thumbnails) = (db.clone(), paths.clone(), args.thumbnails);
                let (matching, language) = (args.match_after_scan, args.language.clone());
                tokio::spawn(async move {
                    let every = std::time::Duration::from_secs(minutes * 60);
                    loop {
                        scan_and_report(&db, &paths, None, thumbnails, false).await;
                        if matching {
                            match_and_report(&db, &paths, None, &language, false, false).await;
                        }
                        tokio::time::sleep(every).await;
                    }
                });
            }
            let ffmpeg = kinora_media::tool_path("ffmpeg");
            let (encoder, notes) = hwenc::choose(&ffmpeg, &args.hw_encoder).await;
            for note in &notes {
                tracing::warn!("hardware encoder not used: {note}");
            }
            if encoder.is_hardware() {
                tracing::info!("encoding video with {} (hardware)", encoder.codec());
            } else if args.hw_encoder != hwenc::Choice::None {
                tracing::info!("no hardware encoder works here; encoding video with libx264");
            }
            let state = Arc::new(
                AppState::new(db.clone(), paths, args.max_transcodes)
                    .with_backups(args.backup_dir, args.backup_hours, args.keep_backups)
                    .with_allowed_hosts(args.allowed_hosts)
                    .with_torrent_cast(args.torrent_cast)
                    .with_max_transcode_height(args.max_transcode_height)
                    .with_video_encoder(encoder),
            );
            kinora_server::serve(state, listener, async {
                stop.await;
                tracing::info!("stopping");
            })
            .await?;
        }
        "backup" => {
            kinora_server::snapshot(
                &db,
                args.backup_dir.unwrap_or_else(|| paths.backups()),
                args.keep_backups,
            )
            .await?;
            println!("Server database backup verified");
        }
        "add-user" => {
            let name = args.name.context("add-user needs a NAME")?;
            let password = read_password(args.password_stdin)?;
            let user = db
                .create_user(&name, &hash(password).await?, args.admin)
                .await?;
            println!(
                "created {} (id {}){}",
                user.name,
                user.id,
                if user.is_admin { ", administrator" } else { "" }
            );
        }
        "set-password" => {
            let name = args.name.context("set-password needs a NAME")?;
            let user = find_user(&db, &name).await?;
            let password = read_password(args.password_stdin)?;
            db.set_password_hash(user.id, &hash(password).await?)
                .await?;
            println!(
                "changed the password of {}; their sessions have ended",
                user.name
            );
        }
        "delete-user" => {
            let name = args.name.context("delete-user needs a NAME")?;
            let user = find_user(&db, &name).await?;
            db.delete_user(user.id).await?;
            println!("deleted {}", user.name);
        }
        "list-users" => {
            let users = db.list_users().await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&users)?);
            } else {
                for u in &users {
                    println!(
                        "{:>4}  {}{}{}",
                        u.id,
                        u.name,
                        if u.is_admin { "  (administrator)" } else { "" },
                        if u.has_password {
                            ""
                        } else {
                            "  (cannot sign in)"
                        }
                    );
                }
            }
        }
        "add-library" => {
            let name = args.name.context("add-library needs a NAME")?;
            let kind = args.kind.context("add-library needs --kind KIND")?;
            let library = libraries::add_library(&db, &name, &kind, &args.rest).await?;
            println!(
                "created {} ({}, {} folder{}); run `kinora-server scan {:?}` or serve with --scan-every",
                library.name,
                library.kind.as_str(),
                library.folders.len(),
                if library.folders.len() == 1 { "" } else { "s" },
                library.name
            );
        }
        "remove-library" => {
            let name = args.name.context("remove-library needs a NAME")?;
            let library = libraries::find_library(&db, &name).await?;
            db.delete_library(library.id).await?;
            println!(
                "removed {} (the files themselves are untouched)",
                library.name
            );
        }
        "list-libraries" => {
            let listed = db.list_libraries().await?;
            if args.json {
                let view: Vec<LibraryJson> = listed
                    .iter()
                    .map(|l| LibraryJson {
                        id: l.id,
                        name: l.name.clone(),
                        kind: l.kind,
                        folders: l.folders.iter().map(|f| f.path.clone()).collect(),
                        scannable: libraries::scannable(l),
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                for l in &listed {
                    println!("{:>4}  {}  ({})", l.id, l.name, l.kind.as_str());
                    for f in &l.folders {
                        println!("        {}", f.path);
                    }
                    if !libraries::scannable(l) {
                        println!("        (on a share: scanned by the desktop app)");
                    }
                }
            }
        }
        "match" => {
            if !match_and_report(
                &db,
                &paths,
                args.name.as_deref(),
                &args.language,
                args.retry,
                true,
            )
            .await
            {
                std::process::exit(1);
            }
        }
        "scan" => {
            if !scan_and_report(&db, &paths, args.name.as_deref(), args.thumbnails, true).await {
                std::process::exit(1);
            }
        }
        other => bail!("unknown command {other}\n\n{USAGE}"),
    }
    db.close().await;
    Ok(())
}
