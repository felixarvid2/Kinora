//! Keep a preview silent and out of history until the server grants ownership.
use super::*;

pub(super) struct Stage {
    pub id: String,
    pub location: String,
    pub start: Option<f64>,
    pub frame: bool,
    pub opened: bool,
}

impl PlaybackService {
    pub fn screen_pending(&self) -> bool {
        self.lock().screen.is_some()
    }

    pub fn screen_held(&self) -> bool {
        self.lock()
            .screen
            .as_ref()
            .is_some_and(|s| s.start.is_none())
    }

    pub fn screen_stage(
        &self,
        app: &AppHandle,
        location: String,
        action: &str,
        transfer: String,
        seconds: Option<f64>,
    ) -> CommandResult<u16> {
        let mut inner = self.lock();
        let invalid = || CommandError::Playback("screen transfer no longer available".into());
        let player = inner.player.as_ref().filter(|p| p.is_alive());
        let snapshot = player.map(Player::snapshot).filter(|s| !s.idle);
        let matching = snapshot
            .as_ref()
            .is_some_and(|s| s.location.as_ref() == Some(&location));
        let paused = matching
            && snapshot.as_ref().is_some_and(|s| {
                s.paused && !s.buffering && !s.checking_resume && s.resume_review.is_none()
            });
        let edition = inner
            .source
            .as_ref()
            .filter(|(key, _)| key == &location)
            .map(|(_, source)| Layout::from_source(source).edition)
            .unwrap_or_default();
        let sender = matching
            && inner.cast.is_none()
            && inner
                .session
                .as_ref()
                .is_some_and(|s| s.location == location);
        if action == "inspect" && sender && inner.screen.is_none() {
            return Ok(edition);
        }
        if transfer.len() != 22 {
            return Err(invalid());
        }
        if inner.screen.is_none() && inner.cast.is_none() {
            let start = match action {
                "prepare" if snapshot.is_none() && inner.session.is_none() => Some(
                    seconds
                        .filter(|v| (0.0..604800.0).contains(v))
                        .ok_or_else(invalid)?,
                ),
                "hold" if sender && paused => None,
                _ => return Err(invalid()),
            };
            inner.screen = Some(Stage {
                id: transfer,
                location,
                start,
                frame: false,
                opened: false,
            });
            return Ok(edition);
        }
        let stage = inner
            .screen
            .as_ref()
            .filter(|stage| stage.id == transfer && stage.location == location)
            .ok_or_else(invalid)?;
        let target = stage.start.is_some();
        match action {
            "frame" if target => return Ok(u16::from(stage.frame)),
            "check" | "accept" if target && stage.frame && paused && inner.cast.is_none() => {
                if action == "check" {
                    return Ok(edition);
                }
                inner.screen = None;
                drop(inner);
                handle_event(app, &self.inner, PlayerEvent::FileLoaded { location });
            }
            "release" if !target => inner.screen = None,
            "discard" | "complete" if target == (action == "discard") => {
                let preview = target && stage.opened;
                if (matching || preview)
                    && let Some(p) = player
                {
                    let _ = p.stop();
                }
                if preview {
                    inner.discarded_preview = Some(location);
                    inner.restarting = None;
                } else if matching
                    && !target
                    && let Some(session) = &mut inner.session
                {
                    // The receiver owns future progress reports for this title.
                    session.handed_off = true;
                }
                inner.screen = None;
            }
            _ => return Err(invalid()),
        }
        Ok(edition)
    }
}
