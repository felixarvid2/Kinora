//! The TV owns the invitation and is the only side that can approve it.
//! It goes away when the Activity stops or the profile changes.
use crate::{CommandError, CommandResult};
use kinora_cast::phone::{Invitation, Remote, Status};
use serde::Deserialize;
use serde_json::json;
use std::net::Ipv4Addr;
use std::sync::{Mutex, MutexGuard};

#[derive(Default)]
struct Current {
    remote: Option<Remote>,
    generation: u64,
}

static CURRENT: Mutex<Current> = Mutex::new(Current {
    remote: None,
    generation: 0,
});

fn current() -> MutexGuard<'static, Current> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn close() {
    let mut slot = current();
    slot.remote = None;
    slot.generation = slot.generation.wrapping_add(1);
}

#[derive(Deserialize, PartialEq)]
struct Address {
    ip: Ipv4Addr,
    prefix: u8,
    network: String,
}

fn address() -> Option<Address> {
    serde_json::from_value(super::native("tv_lan", json!({})).ok()?).ok()
}

#[tauri::command]
pub async fn tv_invite_phone() -> CommandResult<Invitation> {
    let generation = {
        let mut slot = current();
        slot.generation = slot.generation.wrapping_add(1);
        slot.remote = None;
        slot.generation
    };
    let unavailable = || CommandError::Invalid("No local TV network".into());
    let lan = address().ok_or_else(unavailable)?;
    let (remote, invitation, mut keys) = Remote::start(lan.ip, lan.prefix)
        .await
        .map_err(|_| unavailable())?;
    {
        let mut slot = current();
        if slot.generation != generation {
            return Err(unavailable());
        }
        slot.remote = Some(remote);
    }
    tauri::async_runtime::spawn(async move {
        loop {
            let key = tokio::select! {
                key = keys.recv() => match key { Some(k) => Some(k), None => break },
                _ = tokio::time::sleep(std::time::Duration::from_secs(3)) => None,
            };
            let same_lan = address().as_ref() == Some(&lan);
            let mut slot = current();
            if slot.generation != generation {
                break;
            }
            let Some(remote) = &slot.remote else { break };
            let status = remote.status();
            if !same_lan || status == Status::Closed {
                slot.remote = None;
                break;
            }
            if status == Status::Connected
                && let Some(key) = key
            {
                // A fixed set of keypresses, no text, deep links, shell or
                // general IPC. The Activity also checks foreground focus.
                let _ = super::native("tv_phone_key", json!({"key": key}));
            }
        }
    });
    Ok(invitation)
}

#[tauri::command]
pub fn tv_phone_status(id: String) -> Status {
    current()
        .remote
        .as_ref()
        .filter(|r| r.id == id)
        .map_or(Status::Closed, Remote::status)
}

#[tauri::command]
pub fn tv_confirm_phone(id: String, code: u32) -> bool {
    current()
        .remote
        .as_ref()
        .is_some_and(|r| r.id == id && r.approve(code))
}

#[tauri::command]
pub fn tv_disconnect_phone(id: Option<String>) {
    if let Some(id) = id {
        let mut slot = current();
        if slot.remote.as_ref().is_some_and(|r| r.id == id) {
            slot.remote = None;
            slot.generation = slot.generation.wrapping_add(1);
        }
    } else {
        close();
    }
}
