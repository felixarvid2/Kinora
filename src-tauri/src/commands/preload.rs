//! One short-lived speculative open per profile. Only an exact foreground
//! selection can consume it. A miss always uses the normal play path.
use super::{debrid, stremio};
use crate::{AppState, CommandError, CommandResult, playback::StreamSource};
use kinora_db::StreamReplay;
use kinora_torrent::TorrentRequest;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Listener, State};

#[derive(serde::Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    Direct { url: String },
    Addon { replay: StreamReplay },
    Existing { torrent: TorrentRequest },
}

pub(super) struct Media {
    pub source: StreamSource,
    pub size: u64,
}

struct Ready {
    user: i64,
    location: String,
    target: Target,
    media: Media,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Slot(Mutex<(u64, Option<Ready>)>);

impl Slot {
    pub fn clear(&self) -> u64 {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.0 += 1;
        slot.1 = None;
        slot.0
    }

    pub fn take(&self, user: i64, location: &str, target: &Target) -> Option<Media> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let ready = slot.1.as_ref()?;
        if ready.user != user
            || ready.location != location
            || &ready.target != target
            || ready.at.elapsed() >= Duration::from_secs(7)
        {
            return None;
        }
        slot.1.take().map(|r| r.media)
    }

    pub fn checked(&self, user: i64, url: &str) -> bool {
        let slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.1.as_ref().is_some_and(|r| {
            r.user == user
                && matches!(&r.target,Target::Direct{url:u} if u==url)
                && r.at.elapsed() < Duration::from_secs(7)
        })
    }
}

#[tauri::command]
pub async fn preload_episode(
    app: AppHandle,
    state: State<'_, AppState>,
    service: State<'_, stremio::Stremio>,
    location: String,
    target: Target,
    request_id: u32,
) -> CommandResult<()> {
    if !crate::downloads::preload_wifi() {
        return Ok(());
    }
    if kinora_torrent::Episode::from_location(&location).is_none() {
        return Err(CommandError::Invalid("rd_episode".into()));
    }
    let slot = &service.next;
    let generation = slot.clear();
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(format!("episode-cancel-{request_id}"), move |_| {
        let _ = cancel.send(());
    });
    let prepare = async {
        let media = match &target {
            Target::Direct { url } => {
                if kinora_torrent::Episode::from_location(&location)
                    .and_then(|e| e.matches_url(url))
                    == Some(false)
                {
                    return Err(CommandError::Invalid("wrong_episode".into()));
                }
                let proxy = kinora_network::stremio::open_episode(url)
                    .await
                    .map_err(|e| CommandError::Invalid(e.into()))?;
                Media {
                    source: StreamSource::Debrid(
                        proxy.into(),
                        StreamReplay::Direct { url: url.clone() },
                    ),
                    size: 0,
                }
            }
            Target::Addon { replay } => Media {
                source: stremio::resolve(&state, &service, replay, &location, true).await?,
                size: 0,
            },
            Target::Existing { torrent } => {
                debrid::resolve(
                    &state,
                    &location,
                    debrid::Target::Magnet {
                        torrent: torrent.clone(),
                    },
                    true,
                )
                .await?
            }
        };
        {
            let mut active = slot.0.lock().unwrap_or_else(|e| e.into_inner());
            if active.0 != generation {
                return Ok(());
            }
            active.1 = Some(Ready {
                user: state.db.user_id(),
                location,
                target,
                media,
                at: Instant::now(),
            });
        }
        tokio::time::sleep(Duration::from_secs(7)).await;
        Ok(())
    };
    let result = tokio::select! {
        biased;
        _ = cancelled => Ok(()),
        result = tokio::time::timeout(Duration::from_secs(10), prepare) => result.unwrap_or(Ok(())),
    };
    app.unlisten(listener);
    let mut active = slot.0.lock().unwrap_or_else(|e| e.into_inner());
    if active.0 == generation {
        active.1 = None;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_user_episode_and_source_once_only() {
        let slot = Slot::default();
        let target = || Target::Direct {
            url: "https://films.test/one.mp4".into(),
        };
        let put = |at| {
            slot.0.lock().unwrap().1 = Some(Ready {
                user: 1,
                location: "episode".into(),
                target: target(),
                at,
                media: Media {
                    source: StreamSource::Direct("test".into(), None),
                    size: 7,
                },
            });
        };
        put(Instant::now());
        assert!(slot.take(2, "episode", &target()).is_none());
        assert!(slot.take(1, "other", &target()).is_none());
        assert!(
            slot.take(
                1,
                "episode",
                &Target::Direct {
                    url: "https://films.test/two.mp4".into()
                }
            )
            .is_none()
        );
        assert_eq!(slot.take(1, "episode", &target()).unwrap().size, 7);
        assert!(slot.take(1, "episode", &target()).is_none());
        put(Instant::now() - Duration::from_secs(8));
        assert!(slot.take(1, "episode", &target()).is_none());
        put(Instant::now());
        slot.clear();
        assert!(slot.take(1, "episode", &target()).is_none());
    }
}
