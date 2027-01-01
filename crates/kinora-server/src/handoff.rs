//! Short-lived, account-scoped rendezvous. A take is an atomic, single-use
//! permission to play. A status response never grants that permission.
use super::*;
use kinora_db::handoff::{Action, Device, Media};
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Screens(std::sync::Mutex<Hub>);

#[derive(Default)]
struct Hub {
    devices: HashMap<Vec<u8>, Presence>,
    transfers: HashMap<String, Transfer>,
}

struct Presence {
    user: i64,
    ticket: String,
    device: Device,
    available: bool,
    catalogue: bool,
    seen: Instant,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Offered,
    Ready,
    Committed,
    Taken,
    Finished,
    Cancelled,
}

struct Transfer {
    user: i64,
    sender: Vec<u8>,
    receiver: Vec<u8>,
    device: Device,
    media: Media,
    phase: Phase,
    expires: Instant,
}

fn ticket() -> String {
    auth::new_token()[..22].to_owned()
}

impl Transfer {
    fn active(&self) -> bool {
        !matches!(self.phase, Phase::Finished | Phase::Cancelled)
    }
    fn involves(&self, token: &[u8]) -> bool {
        self.sender == token || self.receiver == token
    }
    fn view(&self, id: &str) -> Value {
        json!({"id":id,"device":self.device,"media":self.media,"phase":self.phase})
    }
}

impl Hub {
    fn busy(&self, token: &[u8]) -> bool {
        self.transfers
            .values()
            .any(|t| t.active() && t.involves(token))
    }

    fn apply(&mut self, user: i64, token: &[u8], action: Action, now: Instant) -> ApiResult<Value> {
        if !action.valid() {
            return Err(ApiError::Invalid("invalid screen request".into()));
        }
        self.devices
            .retain(|_, p| now.duration_since(p.seen) < Duration::from_secs(18));
        self.transfers.retain(|_, t| t.expires > now);
        let expired = || ApiError::NotFound("screen request expired".into());
        let denied = || ApiError::Invalid("screen unavailable".into());
        let id = match &action {
            Action::Poll {
                device,
                available,
                catalogue,
            } => {
                if self.devices.len() >= 1024 && !self.devices.contains_key(token) {
                    return Err(denied());
                }
                let p = self
                    .devices
                    .entry(token.to_vec())
                    .or_insert_with(|| Presence {
                        user,
                        ticket: ticket(),
                        device: *device,
                        available: *available,
                        catalogue: *catalogue,
                        seen: now,
                    });
                p.seen = now;
                p.available = *available;
                p.catalogue = *catalogue;
                p.device = *device;
                let screens: Vec<_> = self.devices.iter().filter(|(k,p)| p.user==user && k.as_slice()!=token && p.available && !self.busy(k))
                    .map(|(_,p)| json!({"ticket":p.ticket,"device":p.device,"catalogue":p.catalogue})).collect();
                let incoming = self
                    .transfers
                    .iter()
                    .find(|(_, t)| {
                        t.user == user && t.receiver == token && t.phase == Phase::Offered
                    })
                    .map(|(id, t)| t.view(id));
                return Ok(json!({"screens":screens,"incoming":incoming}));
            }
            Action::Offer { target, media } => {
                let from = self
                    .devices
                    .get(token)
                    .filter(|p| p.user == user)
                    .ok_or_else(expired)?;
                let (to, p) = self
                    .devices
                    .iter()
                    .find(|(_, p)| p.user == user && &p.ticket == target && p.available)
                    .ok_or_else(expired)?;
                if to == token
                    || self.busy(to)
                    || self.busy(token)
                    || self.transfers.len() >= 1024
                    || (media.catalogue.is_some() && !(from.catalogue && p.catalogue))
                {
                    return Err(denied());
                }
                let id = ticket();
                let t = Transfer {
                    user,
                    sender: token.to_vec(),
                    receiver: to.clone(),
                    device: from.device,
                    media: *media.clone(),
                    phase: Phase::Offered,
                    expires: now + Duration::from_secs(90),
                };
                // Rotate before replying, so replaying the offer cannot ring again.
                self.devices.get_mut(&t.receiver).unwrap().ticket = ticket();
                let reply = t.view(&id);
                self.transfers.insert(id, t);
                return Ok(reply);
            }
            Action::Status { id }
            | Action::Ready { id }
            | Action::Commit { id, .. }
            | Action::Take { id }
            | Action::Finish { id }
            | Action::Cancel { id } => id,
        };
        let t = self
            .transfers
            .get_mut(id)
            .filter(|t| t.user == user && t.involves(token))
            .ok_or_else(expired)?;
        let sender = t.sender == token;
        match (&action, sender, t.phase) {
            (Action::Status { .. }, _, _) | (Action::Cancel { .. }, _, Phase::Cancelled) => (),
            (Action::Ready { .. }, false, Phase::Offered) => t.phase = Phase::Ready,
            (
                Action::Commit {
                    position_ms,
                    paused,
                    ..
                },
                true,
                Phase::Ready,
            ) if *position_ms < t.media.duration_ms => {
                t.media.position_ms = *position_ms;
                t.media.paused = *paused;
                t.phase = Phase::Committed;
                t.expires = now + Duration::from_secs(20);
            }
            (Action::Take { .. }, false, Phase::Committed) => t.phase = Phase::Taken,
            (Action::Finish { .. }, false, Phase::Taken) => t.phase = Phase::Finished,
            (Action::Cancel { .. }, _, Phase::Offered | Phase::Ready | Phase::Committed) => {
                t.phase = Phase::Cancelled
            }
            _ => return Err(denied()),
        }
        Ok(t.view(id))
    }
}

pub(super) async fn exchange(
    State(state): State<Shared>,
    s: Session,
    Json(action): Json<Action>,
) -> ApiResult<Json<Value>> {
    let mut hub = state.screens.0.lock().unwrap_or_else(|e| e.into_inner());
    hub.apply(s.user.id, &s.token_hash, action, Instant::now())
        .map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_expiry_fence_late_messages() {
        let mut h = Hub::default();
        let now = Instant::now();
        for delay in [0, 91, 21] {
            let poll = || Action::Poll {
                device: Device::LivingRoomTv,
                available: true,
                catalogue: false,
            };
            h.apply(1, b"a", poll(), now).unwrap();
            let list = h.apply(1, b"b", poll(), now).unwrap();
            let action = serde_json::from_value(json!({
                "action":"offer", "target":list["screens"][0]["ticket"],
                "media": {"item":2, "edition":0, "durationMs":8000, "positionMs":2000,
                    "paused":false, "audioDelayMs":0, "subtitleDelayMs":0}
            }))
            .unwrap();
            let id = h.apply(1, b"b", action, now).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            if delay == 0 {
                for token in [b"a", b"b"] {
                    let result = h
                        .apply(1, token, Action::Cancel { id: id.clone() }, now)
                        .unwrap();
                    assert_eq!(result["phase"], "cancelled");
                }
            } else if delay == 21 {
                h.apply(1, b"a", Action::Ready { id: id.clone() }, now)
                    .unwrap();
                h.apply(
                    1,
                    b"b",
                    Action::Commit {
                        id: id.clone(),
                        position_ms: 3000,
                        paused: true,
                    },
                    now,
                )
                .unwrap();
                assert!(
                    h.apply(
                        1,
                        b"a",
                        Action::Take { id },
                        now + Duration::from_secs(delay)
                    )
                    .is_err()
                );
                continue;
            }
            assert!(
                h.apply(
                    1,
                    b"a",
                    Action::Ready { id },
                    now + Duration::from_secs(delay)
                )
                .is_err()
            );
        }
    }
}
