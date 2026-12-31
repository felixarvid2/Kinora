//! Manual, single-title synchronization. Nothing runs on startup or playback.
//! One serial lane protects rotating OAuth grants and one-use confirmations.
mod compare;

use crate::{AppState, CommandError, CommandResult};
use compare::Comparison;
use kinora_network::{
    CredentialStore, KeyringStore, new_reference,
    tracking::{Credentials, DeviceGrant, Provider, Tracker},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::State;
use tokio::sync::Mutex;

#[derive(Default)]
pub(crate) struct Connections(Mutex<Pending>);

#[derive(Default)]
struct Pending {
    device: Option<(String, DeviceGrant)>,
    comparison: Option<Comparison>,
}

#[derive(Deserialize, Serialize)]
struct Account {
    binding: String,
    credentials: Credentials,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Direction {
    Import,
    Export,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Command {
    Status,
    Register {
        service: Provider,
    },
    Activate {
        service: Provider,
        client_id: Option<u32>,
    },
    Disconnect {
        service: Provider,
    },
    TraktCode {
        client_id: String,
    },
    TraktPoll {
        id: String,
    },
    Cancel {
        id: String,
    },
    ConnectAnime {
        token: String,
    },
    Titles,
    Preview {
        service: Provider,
        key: String,
        media_id: Option<u32>,
    },
    Apply {
        ticket: String,
        direction: Direction,
    },
}

fn error(message: &str) -> CommandError {
    CommandError::Invalid(message.into())
}

fn key(state: &AppState, provider: Provider) -> String {
    let service = match provider {
        Provider::Trakt => "trakt",
        Provider::AniList => "anilist",
    };
    crate::profiles::credential(
        state.paths.root(),
        format!("watch-{service}-{}", state.db.user_id()),
    )
}

async fn store<T: Send + 'static>(
    work: impl FnOnce(KeyringStore) -> Option<T> + Send + 'static,
) -> CommandResult<T> {
    tokio::task::spawn_blocking(move || work(KeyringStore))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| error("watch_store"))
}

async fn read(state: &AppState, service: Provider) -> CommandResult<Option<Account>> {
    let name = key(state, service);
    store(move |vault| {
        let raw = vault.get(&name).ok()?;
        let account: Option<Account> = raw.as_deref().map(serde_json::from_str).transpose().ok()?;
        if account
            .as_ref()
            .is_some_and(|a| a.credentials.provider() != service)
        {
            return None;
        }
        Some(account)
    })
    .await
}

async fn save(state: &AppState, account: &Account) -> CommandResult<()> {
    let name = key(state, account.credentials.provider());
    let data = serde_json::to_string(account).map_err(|_| error("watch_store"))?;
    store(move |vault| vault.set(&name, &data).ok()).await
}

async fn connect(state: &AppState, credentials: Credentials) -> CommandResult<Value> {
    let account = Account {
        binding: new_reference(),
        credentials,
    };
    save(state, &account).await?;
    Ok(json!({"name":account.credentials.name()}))
}

async fn authorized(api: &Tracker, state: &AppState, service: Provider) -> CommandResult<Account> {
    let mut account = read(state, service)
        .await?
        .ok_or_else(|| error("watch_auth"))?;
    if let Some(new) = api.refreshed(&account.credentials).await.map_err(error)? {
        account.credentials = new;
        save(state, &account).await?;
    }
    Ok(account)
}

#[tauri::command]
pub(crate) async fn watch_accounts(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    command: Command,
) -> CommandResult<Value> {
    let mut pending = connections.0.lock().await;
    if pending
        .device
        .as_ref()
        .is_some_and(|(_, grant)| grant.expired())
    {
        pending.device = None
    }
    match command {
        Command::Register { service } => {
            let url = match service {
                Provider::Trakt => "https://app.trakt.tv/settings/apps",
                Provider::AniList => "https://anilist.co/settings/developer",
            };
            crate::device::open_in_browser(url).map_err(|_| error("watch_browser"))?;
            Ok(Value::Null)
        }
        Command::Activate { service, client_id } => {
            let url = match service {
                Provider::Trakt => "https://auth.trakt.tv/activate".to_owned(),
                Provider::AniList => {
                    let id = client_id
                        .filter(|v| *v > 0)
                        .ok_or_else(|| error("watch_auth"))?;
                    format!(
                        "https://anilist.co/api/v2/oauth/authorize?client_id={id}&response_type=token"
                    )
                }
            };
            crate::device::open_in_browser(&url).map_err(|_| error("watch_browser"))?;
            Ok(Value::Null)
        }
        Command::Status => {
            let trakt = read(&state, Provider::Trakt).await?;
            let anime = read(&state, Provider::AniList).await?;
            Ok(
                json!({"trakt":trakt.as_ref().map(|a|a.credentials.name()),"anilist":anime.as_ref().map(|a|a.credentials.name())}),
            )
        }
        Command::Disconnect { service } => {
            pending.comparison = None;
            if service == Provider::Trakt {
                pending.device = None
            }
            let name = key(&state, service);
            store(move |vault| vault.delete(&name).ok()).await?;
            Ok(Value::Null)
        }
        Command::TraktCode { client_id } => {
            pending.device = None;
            pending.comparison = None;
            let grant = Tracker::new()
                .map_err(error)?
                .start(&client_id)
                .await
                .map_err(error)?;
            let id = new_reference();
            let reply = json!({"id":id,"code":grant.code(),"waitMs":grant.wait_ms()});
            pending.device = Some((id, grant));
            Ok(reply)
        }
        Command::TraktPoll { id } => {
            let (_, grant) = pending
                .device
                .as_mut()
                .filter(|(key, _)| key == &id)
                .ok_or_else(|| error("watch_expired"))?;
            let result = Tracker::new().map_err(error)?.poll(grant).await;
            if matches!(result, Ok(None)) {
                return Ok(json!({"waitMs":grant.wait_ms()}));
            }
            pending.device = None;
            let credentials = result
                .map_err(error)?
                .ok_or_else(|| error("watch_expired"))?;
            pending.comparison = None;
            connect(&state, credentials).await
        }
        Command::Cancel { id } => {
            if pending.device.as_ref().is_some_and(|(key, _)| key == &id) {
                pending.device = None
            }
            Ok(Value::Null)
        }
        Command::ConnectAnime { token } => {
            pending.comparison = None;
            let credentials = Tracker::new()
                .map_err(error)?
                .ani_login(&token)
                .await
                .map_err(error)?;
            connect(&state, credentials).await
        }
        Command::Titles => Ok(json!(state.db.watch_titles().await?)),
        Command::Preview {
            service,
            key,
            media_id,
        } => {
            pending.comparison = None;
            let api = Tracker::new().map_err(error)?;
            let account = authorized(&api, &state, service).await?;
            let comparison = Comparison::preview(&api, &state.db, &account, &key, media_id).await?;
            let reply = comparison.describe();
            pending.comparison = Some(comparison);
            Ok(reply)
        }
        Command::Apply { ticket, direction } => {
            let comparison = pending
                .comparison
                .take()
                .ok_or_else(|| error("watch_changed"))?;
            let service = comparison.provider(&ticket)?;
            let api = Tracker::new().map_err(error)?;
            let account = authorized(&api, &state, service).await?;
            let count = comparison
                .apply(&api, &state.db, &account, direction)
                .await?;
            Ok(json!({"count":count}))
        }
    }
}
