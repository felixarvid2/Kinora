//! Server-owned media has its own indices. Only advertise tracks from the
//! active input. Reuse its reader, but retire old URLs and encoded parts.
use super::*;
use kinora_core::language::canonical;

// Media indices range from 0 to 1024. The protocol uses positive ids.
const SIDECAR: i64 = 1026;

pub(super) fn track_command(
    tracks: &[TrackChoice],
    audio: bool,
    id: Option<i64>,
) -> Option<Control> {
    let Some(id) = id else {
        return (!audio && tracks.iter().any(|t| !t.audio && t.selected))
            .then_some(Control::Subtitle(None));
    };
    tracks
        .iter()
        .find(|t| t.audio == audio && t.id == id && !t.selected)?;
    Some(if audio {
        Control::Audio(id)
    } else {
        Control::Subtitle(Some(id))
    })
}

impl Handoff {
    pub(super) fn choices(&self) -> Vec<TrackChoice> {
        let target = &self.target;
        let mut menu = Vec::new();
        if let Some((_, language)) = &self.sidecar {
            menu.push(TrackChoice {
                audio: false,
                id: SIDECAR,
                language: language.clone(),
                selected: target.external.is_some(),
                hearing_impaired: false,
                forced: false,
            });
        }
        let Some(probe) = &self.probe else {
            return menu;
        };
        let first = probe
            .streams
            .iter()
            .find(|s| s.kind == StreamKind::Audio)
            .map(|s| s.index);
        for s in &probe.streams {
            if !(0..=1024).contains(&s.index) {
                continue;
            }
            let audio = s.kind == StreamKind::Audio;
            if !audio
                && !(s.kind == StreamKind::Subtitle
                    && s.codec.as_deref().is_some_and(|codec| {
                        matches!(
                            codec,
                            "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text"
                        ) || kinora_cast::bitmap_subtitle(codec)
                            && target.delay_ms.unsigned_abs() <= 10_000
                    }))
            {
                continue;
            }
            let selected = if audio {
                target.audio.map(i64::from).or(first)
            } else {
                target.subtitle.map(i64::from)
            };
            let language = canonical(
                s.language
                    .as_deref()
                    .filter(|v| valid_tag(v))
                    .unwrap_or("und"),
            );
            let hearing_impaired = s.title.as_deref().is_some_and(|title| {
                title
                    .split(|c: char| !c.is_alphabetic())
                    .any(|w| w.eq_ignore_ascii_case("sdh") || w.eq_ignore_ascii_case("cc"))
            });
            menu.push(TrackChoice {
                audio,
                id: s.index + 1,
                language,
                selected: selected == Some(s.index),
                forced: s.is_forced,
                hearing_impaired,
            });
        }
        // Keep the active tracks reachable even on files with hundreds of streams.
        if menu.len() > 64 {
            menu.sort_by_key(|t| !t.selected);
            menu.truncate(64);
        }
        menu
    }

    pub(super) fn switch(&mut self, change: SessionEnd) -> ApiResult<()> {
        let (audio, id) = match change {
            SessionEnd::Audio(id) => (true, Some(id)),
            SessionEnd::Subtitle(id) => (false, id),
            _ => return Err(missing()),
        };
        let menu = self.choices();
        track_command(&menu, audio, id).ok_or_else(missing)?;
        let language = menu
            .iter()
            .find(|t| t.audio == audio && Some(t.id) == id)
            .map(|t| t.language.clone());
        let index = id.filter(|i| *i != SIDECAR).map(|i| (i - 1) as u32);
        if audio {
            self.audio_language = language;
            self.target.audio = index;
        } else {
            self.language = language;
            self.target.subtitle = index;
            self.target.external = self
                .sidecar
                .as_ref()
                .filter(|_| id == Some(SIDECAR))
                .map(|(data, _)| data.clone());
            self.target.burn_in = index
                .and_then(|i| {
                    self.probe
                        .as_ref()?
                        .streams
                        .iter()
                        .find(|s| s.kind == StreamKind::Subtitle && s.index == i64::from(i))
                })
                .and_then(|s| s.codec.as_deref())
                .is_some_and(kinora_cast::bitmap_subtitle);
        }
        validate(&self.target)
    }
}

impl Lease {
    pub(super) fn replace(&mut self, owner: &[u8], req: &Handoff) -> ApiResult<String> {
        let key = auth::new_token();
        let mut grants = self.state.casts.lock();
        if grants.get(&self.hash).is_none_or(|g| g.owner != owner) {
            return Err(missing());
        }
        let mut grant = grants.remove(&self.hash).ok_or_else(missing)?;
        grant.target = req.target.clone();
        grant.language = req.subtitle_language().filter(|_| !req.target.burn_in);
        grant.slot = Default::default();
        grant.last = Instant::now();
        self.hash = auth::token_hash(&key);
        grants.insert(self.hash.clone(), grant);
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_uses_authoritative_indices_and_can_return_to_a_sidecar() {
        let mut req = super::super::tests::request(None);
        let sidecar = Arc::new(b"WEBVTT\n".to_vec());
        req.sidecar = Some((sidecar.clone(), "sv".into()));
        req.target.external = Some(sidecar.clone());
        req.probe=Some(kinora_media::probe::parse(br#"{"streams":[
            {"index":0,"codec_type":"video","codec_name":"h264"},
            {"index":1,"codec_type":"audio","codec_name":"aac","tags":{"language":"eng"}},
            {"index":2,"codec_type":"audio","codec_name":"ac3","tags":{"language":"swe"}},
            {"index":3,"codec_type":"subtitle","codec_name":"hdmv_pgs_subtitle","tags":{"language":"eng","title":"SDH"}},
            {"index":4,"codec_type":"subtitle","codec_name":"subrip","tags":{"language":"deu"}},
            {"index":5,"codec_type":"attachment","codec_name":"ttf"}],"format":{}}"#).unwrap());
        let choices = req.choices();
        assert_eq!(choices.len(), 5);
        assert!(choices[0].selected && choices[1].selected && choices[3].hearing_impaired);
        assert!(track_command(&choices, true, None).is_none());
        assert!(track_command(&choices, false, Some(3)).is_none());
        assert!(req.switch(SessionEnd::Audio(4)).is_err());
        assert!(req.switch(SessionEnd::Subtitle(Some(6))).is_err());
        req.language = None;
        req.switch(SessionEnd::Audio(3)).unwrap();
        assert_eq!(req.audio_language.as_deref(), Some("sv"));
        assert_eq!(req.target.audio, Some(2));
        assert_eq!(req.subtitle_language().as_deref(), Some("und"));
        req.switch(SessionEnd::Subtitle(Some(4))).unwrap();
        assert!(req.target.burn_in && req.target.external.is_none());
        assert_eq!(req.target.subtitle, Some(3));
        req.switch(SessionEnd::Subtitle(Some(5))).unwrap();
        assert!(!req.target.burn_in);
        assert_eq!(req.language.as_deref(), Some("de"));
        req.switch(SessionEnd::Subtitle(None)).unwrap();
        assert!(req.language.is_none() && req.target.subtitle.is_none());
        assert_eq!(req.subtitle_language(), None);
        req.switch(SessionEnd::Subtitle(Some(SIDECAR))).unwrap();
        assert!(Arc::ptr_eq(req.target.external.as_ref().unwrap(), &sidecar));
        assert_eq!(req.language.as_deref(), Some("sv"));
    }
}
