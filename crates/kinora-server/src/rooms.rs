//! Watch together. The host publishes a clock, never a media URL or login.
//! Each participant streams the same server edition with their own account.
use super::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_ROOMS: usize = 64;
const MAX_VIEWERS: usize = 8;
const IDLE: Duration = Duration::from_secs(90);
const LIFETIME: Duration = Duration::from_secs(8 * 3600);
const STALE: Duration = Duration::from_secs(6);
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Default)]
pub(crate) struct Rooms(Mutex<HashMap<String, Room>>);

struct Room {
    owner: Vec<u8>,
    guests: HashMap<Vec<u8>, Instant>,
    item: i64,
    file: i64,
    code: String,
    sequence: u64,
    created: Instant,
    updated: Instant,
    position_ms: u64,
    playing: bool,
    rate: f64,
}

fn unavailable() -> ApiError {
    ApiError::NotFound("Viewing room unavailable".into())
}

impl Room {
    fn contains(&self, login: &[u8]) -> bool {
        self.owner == login || self.guests.contains_key(login)
    }

    fn keep(&mut self, now: Instant) -> bool {
        self.guests
            .retain(|_, last| now.duration_since(*last) < IDLE);
        now.duration_since(self.updated) < IDLE && now.duration_since(self.created) < LIFETIME
    }

    fn snapshot(&self, tag: &str, login: &[u8], now: Instant) -> serde_json::Value {
        let elapsed = now.duration_since(self.updated);
        // Freeze at a known time instead of racing ahead of a disconnected host.
        let paused = elapsed > STALE;
        let delta = if self.playing {
            (elapsed.min(STALE).as_secs_f64() * 1000. * self.rate) as u64
        } else {
            0
        };
        let leader = login == self.owner;
        json!({"tag":tag, "item":self.item, "code":leader.then_some(&self.code),
            "host":leader,"viewers":self.guests.len()+1, "sequence":self.sequence,
            "positionMs":self.position_ms+delta, "playing":self.playing && !paused,
            "waiting":paused,"rate":self.rate})
    }
}

impl Rooms {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Room>> {
        let mut rooms = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        rooms.retain(|_, room| room.keep(now));
        rooms
    }

    pub(crate) fn reap(&self) {
        drop(self.lock())
    }

    pub(crate) fn sign_out(&self, login: &[u8]) {
        self.lock().retain(|_, room| {
            room.guests.remove(login);
            room.owner != login
        });
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Action {
    Open {
        item: i64,
        position_ms: u64,
        playing: bool,
        rate: f64,
    },
    Join {
        code: String,
    },
    Observe {
        tag: String,
    },
    Tick {
        tag: String,
        sequence: u64,
        position_ms: u64,
        playing: bool,
        rate: f64,
    },
    Leave {
        tag: String,
    },
}

fn check(position_ms: u64, rate: f64) -> ApiResult<()> {
    if position_ms > 86_400_000 || !(0.25..=4.0).contains(&rate) {
        return Err(ApiError::Invalid(
            "Invalid playback position or speed".into(),
        ));
    }
    Ok(())
}

fn invitation() -> String {
    let mut random = [0_u8; 10];
    getrandom::fill(&mut random).expect("system random source");
    random
        .iter()
        .map(|b| LETTERS[(b & 31) as usize] as char)
        .collect()
}

type Reply = ApiResult<Json<serde_json::Value>>;

pub(crate) async fn request(
    State(state): State<Shared>,
    s: Session,
    Json(action): Json<Action>,
) -> Reply {
    let login = &s.token_hash;
    let manager = &state.rooms;
    match action {
        Action::Open {
            item,
            position_ms,
            playing,
            rate,
        } => {
            check(position_ms, rate)?;
            let (file, _) = s.db.playable_file(item).await?;
            manager.sign_out(login);
            let mut rooms = manager.lock();
            if rooms.len() >= MAX_ROOMS {
                return Err(ApiError::Busy("Too many viewing rooms".into()));
            }
            let tag = auth::new_token();
            let mut code = invitation();
            while rooms.values().any(|r| r.code == code) {
                code = invitation()
            }
            let now = Instant::now();
            let room = Room {
                item,
                file,
                code,
                owner: login.clone(),
                guests: HashMap::new(),
                sequence: 0,
                created: now,
                updated: now,
                position_ms,
                playing,
                rate,
            };
            let reply = room.snapshot(&tag, login, now);
            rooms.insert(tag, room);
            Ok(Json(reply))
        }
        Action::Tick {
            tag,
            sequence,
            position_ms,
            playing,
            rate,
        } => {
            check(position_ms, rate)?;
            let mut rooms = manager.lock();
            let room = rooms
                .get_mut(&tag)
                .filter(|r| r.owner == *login)
                .ok_or_else(unavailable)?;
            let now = Instant::now();
            if sequence > room.sequence {
                room.position_ms = position_ms;
                room.playing = playing;
                room.rate = rate;
                room.updated = now;
                room.sequence = sequence;
            }
            Ok(Json(room.snapshot(&tag, login, now)))
        }
        Action::Leave { tag } => {
            let mut rooms = manager.lock();
            let room = rooms
                .get_mut(&tag)
                .filter(|r| r.contains(login))
                .ok_or_else(unavailable)?;
            if room.owner == *login {
                rooms.remove(&tag);
            } else {
                room.guests.remove(login);
            }
            Ok(Json(json!(true)))
        }
        action => {
            // A room cannot admit or keep a viewer after the host signs
            // out, chooses another file, or loses their sign-in.
            let (tag, item, file, owner, joining) = {
                let rooms = manager.lock();
                let (tag, room, joining) = match action {
                    Action::Join { code } => {
                        let code = code.replace([' ', '-'], "").to_ascii_uppercase();
                        let (tag, room) = rooms
                            .iter()
                            .find(|(_, r)| r.code == code)
                            .ok_or_else(unavailable)?;
                        (tag.clone(), room, true)
                    }
                    Action::Observe { tag } => {
                        let room = rooms
                            .get(&tag)
                            .filter(|r| r.contains(login))
                            .ok_or_else(unavailable)?;
                        (tag, room, false)
                    }
                    _ => unreachable!(),
                };
                (tag, room.item, room.file, room.owner.clone(), joining)
            };
            let Some(host) = state.db.session_user(&owner).await? else {
                manager.sign_out(&owner);
                return Err(unavailable());
            };
            if !matches!(state.db.for_user(host.id).playable_file(item).await,Ok((id,_)) if id==file)
            {
                manager.lock().remove(&tag);
                return Err(unavailable());
            }
            if s.db.playable_file(item).await?.0 != file {
                return Err(ApiError::Invalid(
                    "Choose the same edition as the host".into(),
                ));
            }
            let mut rooms = manager.lock();
            if joining && rooms.iter().any(|(id, r)| *id != tag && r.contains(login)) {
                return Err(ApiError::Invalid("Leave the current room first".into()));
            }
            let room = rooms
                .get_mut(&tag)
                .filter(|r| joining || r.contains(login))
                .ok_or_else(unavailable)?;
            let now = Instant::now();
            if room.owner != *login {
                if !room.guests.contains_key(login) && room.guests.len() + 1 >= MAX_VIEWERS {
                    return Err(ApiError::Busy("The room is full".into()));
                }
                room.guests.insert(login.clone(), now);
            }
            Ok(Json(room.snapshot(&tag, login, now)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_advances_freezes_then_expires_without_persisting_participants() {
        let now = Instant::now();
        let mut room = Room {
            owner: vec![1],
            guests: HashMap::from([(vec![2], now)]),
            item: 1,
            file: 2,
            code: invitation(),
            sequence: 7,
            created: now,
            updated: now,
            position_ms: 8000,
            playing: true,
            rate: 1.5,
        };
        let guest = room.snapshot("tag", &[2], now + Duration::from_secs(2));
        assert_eq!(guest["positionMs"], 11000);
        assert!(guest["code"].is_null());
        let stale = room.snapshot("tag", &[2], now + Duration::from_secs(8));
        assert_eq!(stale["positionMs"], 17000);
        assert_eq!(stale["playing"], false);
        assert_eq!(stale["waiting"], true);
        assert!(!room.keep(now + IDLE));
        assert!(room.guests.is_empty());
        room.updated = now + LIFETIME;
        assert!(!room.keep(now + LIFETIME));
    }
}
