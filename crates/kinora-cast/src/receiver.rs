//! The optional Web Receiver only gets presentation data, plus a capability
//! tied to a single LOAD. Never include a file path or a provider URL here.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const NAMESPACE: &str = "urn:x-cast:app.kinora.playback.v1";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Receiver {
    pub app_id: String,
    pub artwork: Option<String>,
    pub jumps: Vec<Jump>,
    pub swedish: bool,
    /// Only the owner of the media knows the real track indices.
    #[serde(skip)]
    pub tracks: Vec<TrackChoice>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Jump {
    pub kind: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackChoice {
    pub audio: bool,
    pub id: i64,
    pub language: String,
    pub selected: bool,
    pub hearing_impaired: bool,
    pub forced: bool,
}

impl Receiver {
    pub fn enabled(&self) -> bool {
        self.app_id.len() == 8
            && self.app_id.bytes().all(|c| c.is_ascii_hexdigit())
            && !self.app_id.eq_ignore_ascii_case(super::protocol::APP)
    }

    pub fn validated(&self, duration: Option<f64>) -> Self {
        if !self.enabled() {
            return Self::default();
        }
        let length = duration.unwrap_or_default();
        let mut jumps: Vec<Jump> = vec![];
        for jump in self.jumps.iter().take(8) {
            let intro = jump.kind == "intro";
            if !(jump.start >= 0. && jump.end > jump.start + 1. && jump.end <= length - 1.)
                || if intro {
                    jump.start >= length / 2. || jump.end - jump.start > 300.
                } else {
                    jump.kind != "credits" || jump.start < length / 2.
                }
                || jumps.iter().any(|j| j.kind == jump.kind)
            {
                continue;
            }
            jumps.push(jump.clone());
        }
        let mut tracks = self
            .tracks
            .iter()
            .filter(|t| t.id > 0 && t.id <= i32::MAX as i64)
            .take(64)
            .cloned()
            .collect::<Vec<_>>();
        for track in &mut tracks {
            if track.language.len() > 16
                || !track
                    .language
                    .bytes()
                    .all(|c| c.is_ascii_alphabetic() || c == b'-')
            {
                track.language = "und".into();
            }
        }
        Self {
            app_id: self.app_id.to_ascii_uppercase(),
            jumps,
            tracks,
            swedish: self.swedish,
            artwork: self.artwork.as_ref().filter(|url| public_art(url)).cloned(),
        }
    }
}

/// A personal library address, signed asset or private network host must
/// never be handed to the public Web Receiver. It has a bundled fallback.
fn public_art(value: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    if value.len() > 512
        || url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path().contains('%')
        || value != url.as_str()
    {
        return false;
    }
    let path = url.path();
    match url.host_str() {
        Some("image.tmdb.org") => path.starts_with("/t/p/") && path.ends_with(".jpg"),
        Some("images.metahub.space") => {
            (path.starts_with("/poster/")
                || path.starts_with("/background/")
                || path.starts_with("/episode/"))
                && path.contains("/tt")
                && path.ends_with(".jpg")
        }
        Some("archive.org") => path.starts_with("/services/img/") && !path[14..].contains('/'),
        _ => false,
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Capabilities {
    pub height: u32,
    pub kbps: u32,
}

impl Capabilities {
    pub fn parse(msg: &Value) -> Self {
        Self {
            height: match msg["height"].as_u64() {
                Some(720) => 720,
                Some(2160) => 2160,
                _ => 1080,
            },
            kbps: msg["kbps"].as_u64().unwrap_or_default().min(100_000) as u32,
        }
    }

    pub fn slow(self) -> bool {
        (1..=5500).contains(&self.kbps)
    }
    pub fn lower(self) -> bool {
        self.height == 720 || self.slow()
    }
}

/// Never turn an arbitrary message into a seek, track index or remote
/// command. Verify the app transport, load nonce and current opportunity.
pub(crate) struct Link {
    pub receiver: Receiver,
    pub nonce: String,
    pub caps: Capabilities,
}

impl Link {
    pub fn new(receiver: Receiver) -> anyhow::Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random)
            .map_err(|_| anyhow::anyhow!("Cannot initialise Cast controls"))?;
        Ok(Self {
            receiver,
            nonce: format!("{:032x}", u128::from_be_bytes(random)),
            caps: Capabilities::default(),
        })
    }

    pub fn decorate(&self, msg: &mut Value, offset: f64) {
        let receiver = &self.receiver;
        if let Some(url) = &receiver.artwork {
            msg["media"]["metadata"]["images"] = json!([{"url":url}]);
        }
        msg["media"]["customData"] = json!({"kinora":{
            "version":1,"nonce":self.nonce, "offset":offset, "swedish":receiver.swedish,
            "jumps":receiver.jumps, "tracks":receiver.tracks,
            "height":self.caps.height,"kbps":self.caps.kbps,
        }});
    }

    pub fn action(&self, msg: &Value, position: f64) -> Option<super::Control> {
        if msg["nonce"] != self.nonce {
            return None;
        }
        match msg["type"].as_str()? {
            "SKIP" => {
                let jump = self.receiver.jumps.iter().find(|j| {
                    msg["kind"] == j.kind && position + 1.5 >= j.start && position < j.end - 0.5
                })?;
                Some(super::Control::Seek(jump.end))
            }
            "TRACK" => {
                let audio = msg["audio"].as_bool()?;
                if !audio
                    && msg.get("id").is_some_and(Value::is_null)
                    && self.receiver.tracks.iter().any(|t| !t.audio && t.selected)
                {
                    return Some(super::Control::Subtitle(None));
                }
                let id = msg["id"].as_i64()?;
                self.receiver
                    .tracks
                    .iter()
                    .find(|t| t.audio == audio && t.id == id && !t.selected)?;
                Some(if audio {
                    super::Control::Audio(id)
                } else {
                    super::Control::Subtitle(Some(id))
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_art_can_leave_the_device() {
        assert!(public_art(
            "https://images.metahub.space/poster/medium/tt1234567/img.jpg"
        ));
        assert!(public_art("https://archive.org/services/img/test"));
        for url in [
            "http://localhost:9000/private",
            "https://image.tmdb.org/t/p/w300/x.jpg?token=secret",
            "https://images.metahub.space.attacker.example/poster/tt12/img.jpg",
            "https://name@archive.org/services/img/film",
            "https://archive.org/services/img/a/b",
            "https://my.server/private.jpg",
        ] {
            assert!(!public_art(url));
        }
    }

    #[test]
    fn a_remote_only_selects_a_known_track_or_an_active_marker() {
        let receiver: Receiver = serde_json::from_value(
            json!({"appId":"abcd1234","artwork":"https://my.server/token",
            "jumps":[{"kind":"intro","start":4,"end":10},{"kind":"intro","start":20,"end":30},
                {"kind":"credits","start":1,"end":98},{"kind":"credits","start":60,"end":10000}]}),
        )
        .unwrap();
        let mut receiver = receiver.validated(Some(100.));
        assert_eq!(receiver.app_id, "ABCD1234");
        assert_eq!(receiver.jumps.len(), 1);
        assert!(receiver.artwork.is_none());
        receiver.tracks.push(TrackChoice {
            audio: true,
            id: 3,
            language: "en".into(),
            selected: false,
            hearing_impaired: false,
            forced: false,
        });
        let link = Link::new(receiver).unwrap();
        let jump = json!({"type":"SKIP","nonce":link.nonce,"kind":"intro","position":800});
        assert!(matches!(
            link.action(&jump, 5.),
            Some(super::super::Control::Seek(10.))
        ));
        assert!(link.action(&jump, 20.).is_none());
        let mut track = json!({"type":"TRACK","nonce":link.nonce,"audio":true,"id":3});
        assert!(matches!(
            link.action(&track, 0.),
            Some(super::super::Control::Audio(3))
        ));
        track["id"] = 7.into();
        assert!(link.action(&track, 0.).is_none());
        assert!(
            link.action(&json!({"type":"SKIP","nonce":"stale","kind":"intro"}), 5.)
                .is_none()
        );
    }
}
