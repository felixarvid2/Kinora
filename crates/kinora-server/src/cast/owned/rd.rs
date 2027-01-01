//! Optional Real-Debrid assistance for one server-owned Cast session.
//! The client proves the original file, never sends a provider credential.
//! Only ready, explicitly selected transfers may become a new episode.
pub(crate) mod access;
use super::*;
use kinora_network::debrid::{CastIdentity, CastRenewal, Debrid, Info};
use kinora_torrent::Episode;
use std::sync::{LazyLock, Weak};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Request {
    renew: bool,
    next: bool,
    identity: CastIdentity,
    transfer: Option<String>,
    file: Option<usize>,
}

#[derive(Clone)]
enum Selection {
    Exact(String, usize),
    Download(String),
}

impl Selection {
    async fn fresh(
        &self,
        api: &Debrid,
        bytes: u64,
    ) -> kinora_network::debrid::Result<reqwest::Url> {
        match self {
            Self::Download(link) => api.previous_cast(link, bytes).await,
            Self::Exact(transfer, file) => {
                let info = api.info(transfer).await?;
                if !info.files.iter().any(|f| f.id == *file && f.bytes == bytes) {
                    return Err("rd_file");
                }
                api.cast_file(&info, *file).await
            }
        }
    }

    fn renewal(&self, permit: Weak<access::Permit>, bytes: u64) -> CastRenewal {
        let selection = self.clone();
        Arc::new(move || {
            let permit = permit.clone();
            let selection = selection.clone();
            Box::pin(async move {
                let p = permit.upgrade().ok_or("rd_access")?;
                if !p.check(true, false).await {
                    return Err("rd_access");
                }
                let fresh = selection.fresh(&p.api, bytes).await?;
                if !p.check(true, false).await {
                    return Err("rd_access");
                }
                Ok(fresh)
            })
        })
    }
}

pub(super) struct Plan {
    permit: Weak<access::Permit>,
    selection: Selection,
    pub(super) renew: bool,
    pub(super) next: bool,
    bytes: u64,
    name: String,
    series: String,
    advanced: u32,
}

// An exact series stem is required across separate cloud transfers.
// A pack may use just SxxEyy as long as it contains the current episode.
fn stem(file: &str) -> String {
    static EP: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:^|[^a-z0-9])(?:s[0-9]{1,3}[ ._-]*e|[0-9]{1,2}x)[0-9]{1,4}(?:[^a-z0-9]|$)",
        )
        .unwrap()
    });
    let base = file.rsplit(['/', '\\']).next().unwrap_or_default();
    let Some(marker) = EP.find(base) else {
        return String::new();
    };
    base[..marker.start()]
        .split(|c: char| !c.is_alphanumeric())
        .filter(|v| !v.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn video(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "mkv" | "mp4" | "m4v" | "avi" | "webm" | "mov" | "ts" | "m2ts"
        )
    }) && !name
        .split(|c: char| !c.is_alphanumeric())
        .any(|s| s.eq_ignore_ascii_case("sample") || s.eq_ignore_ascii_case("trailer"))
}

// Multi-episode files are ambiguous even if the wanted marker is first.
fn single_episode(file: &str, wanted: Episode) -> bool {
    static MARKER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|[^a-z0-9])(?:s[0-9]{1,3}[ ._-]*e|[0-9]{1,2}x)[0-9]{1,4}")
            .unwrap()
    });
    static MORE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:[ ._-]*e[0-9]|-[0-9]{1,2}(?:$|[^0-9]))").unwrap()
    });
    let base = file.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut markers = MARKER.find_iter(base);
    let Some(marker) = markers.next() else {
        return false;
    };
    wanted.matches_filename(base) == Some(true)
        && markers.next().is_none()
        && !MORE.is_match(&base[marker.end()..])
}

fn next_in(info: &Info, episode: Episode, current_name: &str, pack: bool) -> Option<usize> {
    let series = stem(current_name);
    let next = Episode {
        season: episode.season,
        number: episode.number.checked_add(1)?,
    };
    let mut candidates = info.files.iter().filter(|file| {
        if !info.can_play(file.id)
            || file.bytes == 0
            || !video(&file.path)
            || !single_episode(&file.path, next)
        {
            return false;
        }
        let title = stem(&file.path);
        (pack && title.is_empty() && series.is_empty()) || (!series.is_empty() && title == series)
    });
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate.id)
}

struct Next {
    transfer: String,
    file: usize,
    info: Info,
}

pub(super) struct Rights(Weak<access::Permit>);
impl Rights {
    pub(super) fn active(&self) -> bool {
        self.0.upgrade().is_some_and(|p| p.active())
    }
}

impl Plan {
    pub(super) fn rights(&self) -> Rights {
        Rights(self.permit.clone())
    }
    pub(super) async fn may_start(&self) -> bool {
        let Some(p) = self.permit.upgrade() else {
            return false;
        };
        self.next && p.check(false, true).await
    }

    pub(super) async fn authorize(
        state: &Shared,
        s: &Session,
        req: &mut Handoff,
        options: Request,
    ) -> ApiResult<Self> {
        let Some(StreamSource::Rd {
            link,
            identity,
            renew,
        }) = &mut req.source
        else {
            return Err(ApiError::Invalid(
                "RD+ permission applies only to a cloud video".into(),
            ));
        };
        let episode = req.location.as_deref().and_then(Episode::from_location);
        if (!options.renew && !options.next)
            || (options.next && episode.is_none())
            || options.identity.size == 0
        {
            return Err(ApiError::Invalid(
                "Choose an applicable RD+ permission".into(),
            ));
        }
        let permit = state
            .delegations
            .access(s, options.renew, options.next)
            .await?;
        let selection = match (options.transfer, options.file) {
            (Some(id), Some(i))
                if i > 0
                    && !id.is_empty()
                    && id.len() <= 128
                    && id.bytes().all(|c| c.is_ascii_alphanumeric()) =>
            {
                Selection::Exact(id, i)
            }
            (None, None) => Selection::Download(link.clone()),
            _ => return Err(ApiError::Invalid("Invalid RD+ file".into())),
        };
        let bytes = options.identity.size;
        if options.renew {
            *renew = Some(selection.renewal(permit.clone(), bytes));
        }
        *identity = Some(options.identity);
        let basename = link
            .split(['?', '#'])
            .next()
            .and_then(|path| path.rsplit('/').next())
            .unwrap_or_default();
        let name = percent_encoding::percent_decode_str(basename)
            .decode_utf8()
            .unwrap_or_default()
            .into_owned();
        let series = req
            .title
            .as_deref()
            .filter(|t| t.len() <= 300 && !t.contains(['\n', '\r', '/', '\\', '?', '@', '=']))
            .and_then(|t| t.split(" · ").next())
            .unwrap_or("Kinora Streams")
            .to_owned();
        Ok(Self {
            permit,
            selection,
            renew: options.renew,
            next: options.next,
            bytes,
            name,
            series,
            advanced: 0,
        })
    }

    async fn find_next(&self, p: &access::Permit, episode: Episode) -> ApiResult<Option<Next>> {
        if episode.number >= 9999 || episode.season > 999 {
            return Ok(None);
        }
        let mut current = self.name.clone();
        let mut same_transfer = None;
        if let Selection::Exact(id, file) = &self.selection {
            let info = p.api.info(id).await.map_err(|_| missing())?;
            let old = info
                .files
                .iter()
                .find(|f| f.id == *file && f.bytes == self.bytes && info.can_play(f.id))
                .ok_or_else(missing)?;
            current = old.path.clone();
            if !single_episode(&current, episode) {
                return Ok(None);
            }
            if let Some(file) = next_in(&info, episode, &current, true) {
                return Ok(Some(Next {
                    info,
                    transfer: id.clone(),
                    file,
                }));
            }
            same_transfer = Some(id);
        }
        if !single_episode(&current, episode)
            || stem(&current).is_empty()
            || !p.check(false, true).await
        {
            return Ok(None);
        }
        let series = stem(&current);
        let next = Episode {
            season: episode.season,
            number: episode.number + 1,
        };
        // Check a small, bounded set. Do not query an indexer or select any new files.
        let mut choice = None;
        let mut seen = std::collections::HashSet::new();
        let mut pages = p.api.transfer_pages();
        while p.check(false, true).await {
            let Some(page) = pages.next().await.map_err(|_| missing())? else {
                break;
            };
            for t in page
                .into_iter()
                .filter(|t| t.status == "downloaded" && Some(&t.id) != same_transfer)
                .filter(|t| {
                    t.filename.eq_ignore_ascii_case(&current)
                        || (stem(&t.filename) == series
                            && next.matches_filename(&t.filename) == Some(true))
                        || (t
                            .filename
                            .split(|c: char| !c.is_alphanumeric())
                            .filter(|v| !v.is_empty())
                            .map(str::to_lowercase)
                            .collect::<Vec<_>>()
                            .join(" ")
                            .starts_with(&(series.clone() + " s"))
                            && !video(&t.filename))
                })
            {
                if !seen.insert(t.id.clone()) {
                    continue;
                }
                if !p.check(false, true).await {
                    return Ok(None);
                }
                let info = p.api.info(&t.id).await.map_err(|_| missing())?;
                let same = info.files.iter().any(|f| {
                    f.bytes == self.bytes
                        && f.path
                            .rsplit(['/', '\\'])
                            .next()
                            .is_some_and(|v| v.eq_ignore_ascii_case(&current))
                });
                if let Some(file) = next_in(&info, episode, &current, same) {
                    if choice.is_some() {
                        return Ok(None);
                    }
                    choice = Some(Next {
                        info,
                        file,
                        transfer: t.id,
                    });
                }
                if seen.len() == 4 {
                    break;
                }
            }
            if choice.is_some() || seen.len() == 4 {
                break;
            }
        }
        Ok(choice)
    }

    pub(super) async fn advance(&mut self, req: &mut Handoff) -> ApiResult<Option<String>> {
        if !self.next || self.advanced >= 12 {
            return Ok(None);
        }
        let Some(p) = self.permit.upgrade() else {
            return Ok(None);
        };
        if !p.check(false, true).await {
            return Ok(None);
        }
        let location = req.location.as_deref().ok_or_else(missing)?;
        let episode = Episode::from_location(location).ok_or_else(missing)?;
        let Some(Next {
            transfer,
            file,
            info,
        }) = self.find_next(&p, episode).await?
        else {
            return Ok(None);
        };
        if !p.check(false, true).await {
            return Ok(None);
        }
        let selected = info
            .files
            .iter()
            .find(|f| f.id == file)
            .ok_or_else(missing)?;
        let link = p.api.cast_file(&info, file).await.map_err(|_| missing())?;
        let selection = Selection::Exact(transfer, file);
        let renew = self
            .renew
            .then(|| selection.renewal(self.permit.clone(), selected.bytes));
        let stream = DebridStream::cast(link.as_str(), None, renew)
            .await
            .map_err(|_| missing())?;
        if stream.cast_identity().size != selected.bytes {
            return Err(missing());
        }
        let probe = streams(stream.url()).await.ok_or_else(missing)?;
        if !p.check(false, true).await {
            return Ok(None);
        }
        let key = format!(
            "{}/{}",
            location.rsplit_once('/').ok_or_else(missing)?.0,
            episode.number + 1
        );
        if !kinora_db::portable_catalogue_key(&key) {
            return Err(missing());
        }
        apply_probe(req, probe)?;
        self.selection = selection;
        self.name = selected.path.clone();
        self.bytes = selected.bytes;
        self.advanced += 1;
        req.location = Some(key);
        req.source = Some(StreamSource::PreparedRd(stream));
        Ok(Some(format!(
            "{} · S{:02}E{:02}",
            self.series,
            episode.season,
            episode.number + 1
        )))
    }
}

fn apply_probe(req: &mut Handoff, probe: MediaProbe) -> ApiResult<()> {
    use kinora_core::language::{canonical, compatible};
    let duration = probe
        .duration_ms
        .filter(|n| (1..=86400000).contains(n))
        .ok_or_else(missing)?;
    let height = probe
        .video()
        .and_then(|v| v.height)
        .filter(|n| (2..=16384).contains(n))
        .ok_or_else(missing)?;
    let select = |kind: StreamKind, lang: Option<&str>| {
        let requested = canonical(lang?);
        probe
            .streams
            .iter()
            .filter(|s| s.kind == kind && (0..=1024).contains(&s.index))
            .filter(|s| {
                kind == StreamKind::Audio
                    || s.codec.as_deref().is_some_and(|c| {
                        matches!(
                            c,
                            "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text"
                        ) || kinora_cast::bitmap_subtitle(c)
                    })
            })
            .filter_map(|s| {
                let tag = canonical(s.language.as_deref()?);
                compatible(&tag, &requested).then_some(((tag == requested, s.is_default), s))
            })
            .max_by_key(|(score, _)| *score)
            .map(|(_, s)| s)
    };
    let audio = select(StreamKind::Audio, req.audio_language.as_deref());
    let subtitle = select(StreamKind::Subtitle, req.language.as_deref());
    // Avoid starting the next episode on a different explicit language.
    if audio.is_none()
        && req
            .audio_language
            .as_deref()
            .is_some_and(|lang| lang != "und")
        || subtitle.is_none() && req.language.as_deref().is_some_and(|lang| lang != "und")
    {
        return Err(missing());
    }
    req.target.audio = audio.map(|s| s.index as u32);
    req.target.subtitle = subtitle.map(|s| s.index as u32);
    req.target.burn_in = subtitle
        .and_then(|s| s.codec.as_deref())
        .is_some_and(kinora_cast::bitmap_subtitle);
    req.target.external = None;
    req.sidecar = None;
    req.target.duration_ms = duration as u64;
    req.height = Some(height as u32);
    req.presentation.artwork = None;
    req.presentation.jumps.clear();
    req.presentation.tracks.clear();
    req.position_ms = 0;
    req.paused = false;
    req.probe = Some(probe);
    validate(&req.target)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pack(files: &[&str]) -> Info {
        let files = files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                json!({
                    "id":i+1, "path":f, "bytes":200, "selected":1
                })
            })
            .collect::<Vec<_>>();
        serde_json::from_value(json!({"status":"downloaded","progress":100,"links":vec!["cloud";files.len()],"files":files})).unwrap()
    }

    #[test]
    fn only_a_single_selected_matching_episode_can_advance() {
        let current = "Ten Stories.S01E01.Episode.mkv";
        let wanted = "Ten.Stories.s01e02.1080p.mkv";
        let ep = Episode {
            season: 1,
            number: 1,
        };
        let listing = pack(&[
            current,
            "Ten.Stories.s01e02.srt",
            wanted,
            "Ten.Stories.s01e03.mkv",
        ]);
        assert_eq!(next_in(&listing, ep, current, true), Some(3));
        assert_eq!(
            next_in(&pack(&["S01E02.mkv"]), ep, "S01E01.mkv", true),
            Some(1)
        );
        assert_eq!(
            next_in(&pack(&["S01E02.mkv"]), ep, "S01E01.mkv", false),
            None
        );
        for other in [
            "Nine.Stories.S01E02.mkv",
            "Ten.Stories.s01e02e08.mp4",
            "Ten.Stories.s01e02-e04.mp4",
            "Ten.Stories.s01e02.s01e06.mkv",
            "Ten.Stories.S02E02.mkv",
            "Ten.Stories.S01E03.mkv",
            "Ten.Stories.s01e02.sample.mkv",
            "Ten.Stories.S01E02/trailer.mp4",
            "Ten.Stories.s01e02.zip",
        ] {
            assert_eq!(
                next_in(&pack(&[other]), ep, current, false),
                None,
                "{other}"
            );
        }
        let mut two = pack(&[wanted, "Ten.Stories.S01E02.720p.mp4"]);
        assert_eq!(next_in(&two, ep, current, true), None);
        two.files[0].selected = 0;
        assert_eq!(next_in(&two, ep, current, true), None);
        two.status = "queued".into();
        assert_eq!(next_in(&two, ep, current, true), None);
    }

    #[test]
    fn matches_language_again_instead_of_reusing_indices_or_previous_text() {
        let probe = || {
            kinora_media::probe::parse(br#"{"streams":[
            {"index":0,"codec_type":"video","codec_name":"h264","height":720},
            {"index":1,"codec_type":"audio","codec_name":"aac","tags":{"language":"eng"}},
            {"index":2,"codec_type":"audio","codec_name":"aac","tags":{"language":"swe"}},
            {"index":3,"codec_type":"subtitle","codec_name":"hdmv_pgs_subtitle","tags":{"language":"eng"}},
            {"index":4,"codec_type":"subtitle","codec_name":"subrip","tags":{"language":"swe"}}],"format":{"duration":"1800.5"}}"#).unwrap()
        };
        let mut req = super::super::tests::request(None);
        req.audio_language = Some("sv".into());
        req.language = Some("en".into());
        req.target.external = Some(Arc::new(vec![1]));
        req.paused = true;
        apply_probe(&mut req, probe()).unwrap();
        assert_eq!(req.target.audio, Some(2));
        assert!(req.target.burn_in && req.target.external.is_none());
        assert_eq!(req.target.subtitle, Some(3));
        assert_eq!(req.height, Some(720));
        assert_eq!(req.target.duration_ms, 1800500);
        assert!(req.position_ms == 0 && !req.paused);
        req.language = None;
        apply_probe(&mut req, probe()).unwrap();
        assert!(req.target.subtitle.is_none() && !req.target.burn_in);
        req.audio_language = Some("de".into());
        assert!(apply_probe(&mut req, probe()).is_err());
    }

    #[tokio::test]
    async fn revoked_access_cannot_call_the_cloud() {
        let selection = Selection::Exact("a".into(), 2);
        let renew = selection.renewal(Weak::new(), 200);
        assert_eq!(renew().await, Err("rd_access"));
    }
}
