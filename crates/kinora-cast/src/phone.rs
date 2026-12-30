//! Single-use, explicitly approved phone remote for a trusted home network.
//! A browser needs no Kinora account, library access or media credentials.
//! Dropping Remote stops the listener and all active HTTP connections.

mod http;

use anyhow::{Result, ensure};
use serde::Serialize;
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};

const SCAN: Duration = Duration::from_secs(120);
const CONFIRM: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(20 * 60);
const LIMIT: Duration = Duration::from_secs(4 * 60 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Key {
    Up,
    Right,
    Down,
    Left,
    Ok,
    Back,
    Toggle,
    Rewind,
    Forward,
    Stop,
}

impl Key {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "up" => Self::Up,
            "right" => Self::Right,
            "down" => Self::Down,
            "left" => Self::Left,
            "ok" => Self::Ok,
            "back" => Self::Back,
            "toggle" => Self::Toggle,
            "rewind" => Self::Rewind,
            "forward" => Self::Forward,
            "stop" => Self::Stop,
            _ => return None,
        })
    }
}

/// Only sent to the local TV webview, and only at pairing time. No Debug
/// implementation: never log a URL containing an invitation secret.
#[derive(Serialize)]
pub struct Invitation {
    pub id: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Scanning { seconds: u64 },
    Pending { code: u32 },
    Connected,
    Closed,
}

enum Stage {
    Scanning,
    Pending(u32),
    Connected,
    Closed,
}

struct Session {
    stage: Stage,
    token: String,
    peer: Option<Ipv4Addr>,
    deadline: Instant,
    limit: Instant,
    last_key: Option<Instant>,
    sender: mpsc::Sender<Key>,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("randomness unavailable"))?;
    Ok(bytes)
}

fn token() -> Result<String> {
    Ok(random::<24>()?.iter().map(|b| format!("{b:02x}")).collect())
}

impl Session {
    fn status(&self, now: Instant) -> Status {
        if now >= self.deadline || now >= self.limit {
            return Status::Closed;
        }
        match self.stage {
            Stage::Scanning => Status::Scanning {
                seconds: (self.deadline - now).as_secs().max(1),
            },
            Stage::Pending(code) => Status::Pending { code },
            Stage::Connected => Status::Connected,
            Stage::Closed => Status::Closed,
        }
    }

    fn approve(&mut self, code: u32, now: Instant) -> bool {
        if self.status(now) != (Status::Pending { code }) {
            return false;
        }
        self.stage = Stage::Connected;
        self.deadline = now + IDLE;
        true
    }
}

pub struct Remote {
    pub id: String,
    state: Arc<Mutex<Session>>,
    task: JoinHandle<()>,
}

impl Remote {
    /// Bind one Wi-Fi or Ethernet address only, never a wildcard interface.
    pub async fn start(
        ip: Ipv4Addr,
        prefix: u8,
    ) -> Result<(Self, Invitation, mpsc::Receiver<Key>)> {
        ensure!(
            ip.is_private() && (1..=30).contains(&prefix),
            "a private LAN is required"
        );
        Self::listen(ip, prefix).await
    }

    async fn listen(ip: Ipv4Addr, prefix: u8) -> Result<(Self, Invitation, mpsc::Receiver<Key>)> {
        let listener = TcpListener::bind((ip, 0)).await?;
        let host = listener.local_addr()?.to_string();
        let token = token()?;
        let id = u64::from_le_bytes(random()?).to_string();
        let invitation = Invitation {
            id: id.clone(),
            url: format!("http://{host}/#{token}"),
        };
        let (sender, receiver) = mpsc::channel(4);
        let now = Instant::now();
        let state = Arc::new(Mutex::new(Session {
            stage: Stage::Scanning,
            token,
            peer: None,
            deadline: now + SCAN,
            limit: now + LIMIT,
            last_key: None,
            sender,
        }));
        let task = tokio::spawn(http::serve(listener, ip, prefix, host, state.clone()));
        Ok((Self { id, state, task }, invitation, receiver))
    }

    pub fn status(&self) -> Status {
        if self.task.is_finished() {
            return Status::Closed;
        }
        self.state
            .lock()
            .map_or(Status::Closed, |s| s.status(Instant::now()))
    }

    /// The phone's HTTP API deliberately has no route to this method.
    pub fn approve(&self, code: u32) -> bool {
        self.state
            .lock()
            .is_ok_and(|mut s| s.approve(code, Instant::now()))
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Ok(mut session) = self.state.lock() {
            session.stage = Stage::Closed;
        }
        self.task.abort();
    }
}

#[cfg(test)]
mod tests;
