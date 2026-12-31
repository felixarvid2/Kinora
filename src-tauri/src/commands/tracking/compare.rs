//! A preview is scoped to one account, one movie or one explicitly chosen
//! season. Check both snapshots again before consuming the single-use ticket.
use super::{Account, Direction, error};
use crate::{CommandError, CommandResult};
use kinora_db::{Database, WatchTitle};
use kinora_network::{
    new_reference,
    tracking::{Anime, History, Provider, Tracker},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(PartialEq, Eq)]
enum Remote {
    Trakt(History),
    AniList(Anime),
}

impl Remote {
    async fn read(
        api: &Tracker,
        account: &Account,
        local: &WatchTitle,
        media_id: Option<u32>,
    ) -> CommandResult<Self> {
        match account.credentials.provider() {
            Provider::Trakt => {
                let imdb = local.imdb.as_deref().ok_or_else(|| error("watch_match"))?;
                api.history(&account.credentials, imdb, local.season)
                    .await
                    .map(Self::Trakt)
                    .map_err(error)
            }
            Provider::AniList => {
                let id = media_id.ok_or_else(|| error("watch_match"))?;
                api.anime(&account.credentials, id, local.season.is_none())
                    .await
                    .map(Self::AniList)
                    .map_err(error)
            }
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::Trakt(h) => &h.title,
            Self::AniList(a) => &a.title,
        }
    }

    fn watched(&self, n: u32) -> bool {
        match self {
            Self::Trakt(h) => h.watched.contains(&n),
            Self::AniList(a) => {
                n <= a.progress || (a.completed() && a.count.is_some_and(|last| n <= last))
            }
        }
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Changes {
    import: Vec<u32>,
    export: Vec<u32>,
    protected: Vec<u32>,
    progress: Option<u32>,
    complete: bool,
    restricted: bool,
}

impl Changes {
    fn between(local: &WatchTitle, remote: &Remote) -> Self {
        let mut result = Self::default();
        for (&n, item) in &local.episodes {
            if item.when.is_none() && remote.watched(n) {
                if item.started {
                    result.protected.push(n);
                } else {
                    result.import.push(n);
                }
            } else if item.when.is_some() && !remote.watched(n) {
                result.export.push(n);
            }
        }
        if let Remote::AniList(entry) = remote {
            // AniList records a count. Never fill gaps or move a count back.
            // Anything up to the remote count is already known to the service.
            result.progress = Some(entry.progress);
            let mut last = entry.progress;
            result.export.retain(|&n| {
                if last.checked_add(1) == Some(n) && entry.can_advance(n) {
                    last = n;
                    true
                } else {
                    result.restricted = true;
                    false
                }
            });
            result.complete = last > entry.progress && Some(last) == entry.count;
        }
        result
    }
}

pub(super) struct Comparison {
    ticket: String,
    expires: Instant,
    binding: String,
    local: WatchTitle,
    remote: Remote,
    changes: Changes,
}

fn stale() -> CommandError {
    error("watch_changed")
}

async fn selected(db: &Database, key: &str) -> CommandResult<WatchTitle> {
    db.watch_titles()
        .await?
        .into_iter()
        .find(|t| t.key == key)
        .ok_or_else(stale)
}

impl Comparison {
    pub(super) async fn preview(
        api: &Tracker,
        db: &Database,
        account: &Account,
        key: &str,
        id: Option<u32>,
    ) -> CommandResult<Self> {
        let local = selected(db, key).await?;
        let remote = Remote::read(api, account, &local, id).await?;
        let changes = Changes::between(&local, &remote);
        Ok(Self {
            ticket: new_reference(),
            expires: Instant::now() + Duration::from_secs(180),
            binding: account.binding.clone(),
            local,
            remote,
            changes,
        })
    }
    pub(super) fn describe(&self) -> Value {
        json!({"ticket":self.ticket,"local":self.local,"remote":self.remote.title(),"changes":self.changes})
    }
    pub(super) fn provider(&self, ticket: &str) -> CommandResult<Provider> {
        if self.ticket != ticket || Instant::now() >= self.expires {
            return Err(stale());
        }
        Ok(match self.remote {
            Remote::Trakt(_) => Provider::Trakt,
            Remote::AniList(_) => Provider::AniList,
        })
    }

    pub(super) async fn apply(
        self,
        api: &Tracker,
        db: &Database,
        account: &Account,
        direction: Direction,
    ) -> CommandResult<usize> {
        if self.binding != account.binding {
            return Err(stale());
        }
        let selection = match direction {
            Direction::Import => &self.changes.import,
            Direction::Export => &self.changes.export,
        };
        if selection.is_empty() {
            return Err(stale());
        }
        if selection.len() > 500 {
            return Err(error("watch_limit"));
        }
        let media_id = match &self.remote {
            Remote::AniList(entry) => Some(entry.id),
            _ => None,
        };
        if Remote::read(api, account, &self.local, media_id).await? != self.remote
            || selected(db, &self.local.key).await? != self.local
            || Instant::now() >= self.expires
        {
            return Err(stale());
        }
        match direction {
            Direction::Import => db
                .import_watches(&self.local, selection)
                .await
                .map_err(|_| stale())?,
            Direction::Export => match &self.remote {
                Remote::Trakt(history) => {
                    let plays = selection
                        .iter()
                        .map(|n| {
                            self.local.episodes[n]
                                .when
                                .map(|t| (*n, t))
                                .ok_or_else(stale)
                        })
                        .collect::<CommandResult<_>>()?;
                    api.add_history(&account.credentials, history, &plays)
                        .await
                        .map_err(error)?;
                }
                Remote::AniList(entry) => {
                    api.advance(
                        &account.credentials,
                        entry,
                        *selection.last().ok_or_else(stale)?,
                    )
                    .await
                    .map_err(error)?;
                }
            },
        }
        Ok(selection.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinora_db::{PositionUpdate, StreamCatalogueEntry, StreamTitle};

    #[tokio::test]
    async fn never_export_gaps_or_overwrite_a_resume_point() {
        let db = Database::open_in_memory().await.unwrap();
        let root = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
        db.remember_stream_catalogue(&StreamCatalogueEntry {
            item: StreamTitle {
                location: root.into(),
                title: "Series".into(),
                year: None,
                poster: None,
            },
            episodes: (1..=7).map(|n| (2, n)).collect(),
        })
        .await
        .unwrap();
        db.set_stream_watched(root, &[(2, 3), (2, 4), (2, 6)], true)
            .await
            .unwrap();
        db.save_position(&PositionUpdate {
            location: &format!("{root}/2/2"),
            position_ms: 1740000,
            duration_ms: Some(3600000),
            ..Default::default()
        })
        .await
        .unwrap();
        let local = &db.watch_titles().await.unwrap()[0];
        let remote = |status: &str, last: u32| {
            Remote::AniList(Anime {
                id: 11,
                title: "Name".into(),
                count: Some(last),
                progress: 2,
                status: Some(status.into()),
            })
        };
        let changes = Changes::between(local, &remote("CURRENT", 7));
        assert_eq!(changes.protected, [2]);
        assert_eq!(changes.import, [1]);
        assert_eq!(changes.export, [3, 4]);
        assert!(changes.restricted && !changes.complete);
        assert!(Changes::between(local, &remote("CURRENT", 4)).complete);
        assert!(
            Changes::between(local, &remote("PAUSED", 7))
                .export
                .is_empty()
        );
        assert_eq!(
            Changes::between(local, &remote("COMPLETED", 7)).import,
            [1, 5, 7]
        );
    }
}
