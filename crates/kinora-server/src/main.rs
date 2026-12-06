//! `kinora-server`: run the media server, or manage its accounts.

use std::io::BufRead;
use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, bail};
use kinora_core::AppPaths;
use kinora_db::Database;
use kinora_server::{AppState, auth, check_bind};

const USAGE: &str = "\
Usage:
  kinora-server [serve] [--bind ADDRESS:PORT] [--allow-lan] [--allow-host NAME]...
                [--max-transcodes N]
  kinora-server add-user NAME [--admin] [--password-stdin]
  kinora-server set-password NAME [--password-stdin]
  kinora-server delete-user NAME
  kinora-server list-users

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
    admin: bool,
    password_stdin: bool,
    data_dir: Option<String>,
    max_transcodes: usize,
    allowed_hosts: Vec<String>,
}

fn parse_args() -> anyhow::Result<Args> {
    let mut args = Args {
        command: "serve".into(),
        name: None,
        bind: DEFAULT_BIND.into(),
        allow_lan: false,
        admin: false,
        password_stdin: false,
        data_dir: None,
        max_transcodes: 2,
        allowed_hosts: Vec::new(),
    };
    let mut positional = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bind" => args.bind = it.next().context("--bind needs ADDRESS:PORT")?,
            "--data-dir" => args.data_dir = Some(it.next().context("--data-dir needs a folder")?),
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
            "--admin" => args.admin = true,
            "--password-stdin" => args.password_stdin = true,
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
    if let Some(extra) = positional.next() {
        bail!("unexpected argument {extra}\n\n{USAGE}");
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

async fn find_user(db: &Database, name: &str) -> anyhow::Result<kinora_db::User> {
    db.list_users()
        .await?
        .into_iter()
        .find(|u| u.name.eq_ignore_ascii_case(name))
        .with_context(|| format!("no user named {name:?}"))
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
            let local = listener.local_addr()?;
            if local.ip().is_loopback() {
                tracing::info!("listening on http://{local} (this computer only)");
            } else {
                tracing::warn!(
                    "listening on http://{local}, reachable from the local network. Traffic is not encrypted; do not forward this port to the internet."
                );
            }
            let state = Arc::new(
                AppState::new(db.clone(), paths, args.max_transcodes)
                    .with_allowed_hosts(args.allowed_hosts),
            );
            kinora_server::serve(state, listener, async {
                let _ = tokio::signal::ctrl_c().await;
                tracing::info!("stopping");
            })
            .await?;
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
            for u in db.list_users().await? {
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
        other => bail!("unknown command {other}\n\n{USAGE}"),
    }
    db.close().await;
    Ok(())
}
