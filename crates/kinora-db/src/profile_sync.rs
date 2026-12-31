//! Optional per-profile sync. The wire types deliberately have no fields
//! for files, playable URLs, provider credentials or track IDs.
use crate::catalogue_sync::Tx;
use crate::{
    CatalogueBatch, CatalogueDecision, CataloguePoint, CatalogueResult, Database, DbError,
    DbResult, RemoteServer, portable_catalogue_key,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

const MAX_SLOTS: usize = 4096;
const MAX_PROGRESS: usize = 4096;
const MAX_EPISODES: usize = 90_000;
const BASIC_PROGRESS: usize = 150;

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProfileTrack {
    pub language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default)]
    pub forced: bool,
    #[serde(default)]
    pub sdh: bool,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ProfileValue {
    Queue {
        location: String,
        rank: Option<i64>,
    },
    Audio {
        location: String,
        choice: Option<ProfileTrack>,
    },
    Subtitle {
        location: String,
        choice: Option<ProfileTrack>,
    },
    Languages {
        audio: Vec<String>,
        subtitles: Vec<String>,
        auto_select: bool,
    },
    Guide {
        location: String,
        title: String,
        year: Option<i64>,
        episodes: Vec<(u32, u32)>,
    },
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProfileEntry {
    pub revision: i64,
    pub value: ProfileValue,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileBatch {
    pub progress: CatalogueBatch,
    pub extended: bool,
    pub entries: Vec<ProfileEntry>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileReply {
    pub points: Vec<CataloguePoint>,
    pub entries: Vec<ProfileEntry>,
}

fn invalid() -> DbError {
    DbError::Invalid("invalid profile selection".into())
}

pub fn portable_title(key: &str) -> bool {
    if key.contains("/series/") {
        key.len() <= 180 && portable_catalogue_key(&format!("{key}/1/1"))
    } else {
        portable_catalogue_key(key)
    }
}

pub fn catalogue_root(key: &str) -> &str {
    if key.contains("/series/") && portable_catalogue_key(key) {
        key.rsplitn(3, '/').nth(2).unwrap_or(key)
    } else {
        key
    }
}

fn language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let base = parts.next().unwrap_or_default();
    (2..=3).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_alphabetic())
        && tag.len() <= 24
        && parts.all(|s| (2..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

// Titles come from the public catalogue, never from app labels or filenames.
pub fn valid_title(title: &str) -> bool {
    !title.trim().is_empty()
        && title.len() <= 320
        && !title.contains(['/', '\\', '@', '='])
        && !title.to_ascii_lowercase().contains("magnet:?")
        && !title.chars().any(char::is_control)
        && !title
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part.len() >= 32)
}

impl ProfileValue {
    fn slot(&self) -> DbResult<String> {
        match self {
            Self::Queue { location, rank }
                if (portable_title(location) || portable_catalogue_key(location))
                    && rank.is_none_or(|n| (0..=9_007_199_254_740_991).contains(&n)) =>
            {
                Ok(format!("queue/{location}"))
            }
            Self::Languages {
                audio, subtitles, ..
            } if audio.len() <= 64
                && subtitles.len() <= 64
                && audio.iter().chain(subtitles).all(|s| language(s)) =>
            {
                Ok("languages".into())
            }
            Self::Audio { location, choice } | Self::Subtitle { location, choice }
                if portable_title(location)
                    && choice.as_ref().is_none_or(|c| {
                        language(&c.language)
                            && matches!(
                                c.role.as_deref(),
                                None | Some("main" | "description" | "commentary")
                            )
                    }) =>
            {
                let key = if matches!(self, Self::Audio { .. }) {
                    "audio"
                } else {
                    "subtitle"
                };
                Ok(format!("{key}/{location}"))
            }
            Self::Guide {
                location,
                title,
                year,
                episodes,
            } if portable_title(location)
                && valid_title(title)
                && year.is_none_or(|n| (1800..=2500).contains(&n))
                && episodes.len() <= 10000
                && (episodes.is_empty() || location.contains("/series/"))
                && episodes.iter().all(|&(s, e)| s <= 65535 && e <= 65535) =>
            {
                Ok(format!("guide/{location}"))
            }
            _ => Err(invalid()),
        }
    }

    fn priority(&self) -> usize {
        match self {
            Self::Queue { rank: None, .. } => 1,
            Self::Guide { episodes, .. } => episodes.len(),
            Self::Languages {
                audio, subtitles, ..
            } => audio.len() + subtitles.len(),
            _ => 0,
        }
    }
}

fn check(entries: &[ProfileEntry], extended: bool) -> DbResult<()> {
    if entries.len() > MAX_SLOTS || (!extended && !entries.is_empty()) {
        return Err(invalid());
    }
    let mut seen = HashSet::new();
    let mut total = 0;
    for entry in entries {
        if let ProfileValue::Guide { episodes, .. } = &entry.value {
            total += episodes.len();
        }
        if !(1..=1_000_000_000).contains(&entry.revision)
            || !seen.insert(entry.value.slot()?)
            || total > MAX_EPISODES
        {
            return Err(invalid());
        }
    }
    Ok(())
}

impl Database {
    async fn stored_profile(&self, tx: &mut Tx) -> DbResult<BTreeMap<String, ProfileEntry>> {
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT slot,revision,payload FROM profile_entries WHERE user_id = ? ORDER BY slot",
        )
        .bind(self.user_id)
        .fetch_all(&mut **tx)
        .await?;
        rows.into_iter()
            .map(|(slot, revision, payload)| {
                Ok((
                    slot,
                    ProfileEntry {
                        revision,
                        value: serde_json::from_str(&payload)?,
                    },
                ))
            })
            .collect()
    }

    pub async fn profile_entries(&self) -> DbResult<Vec<ProfileEntry>> {
        let mut tx = self.pool.begin().await?;
        let entries = self.stored_profile(&mut tx).await?.into_values().collect();
        tx.commit().await?;
        Ok(entries)
    }

    async fn put_entry(&self, tx: &mut Tx, slot: &str, entry: &ProfileEntry) -> DbResult<()> {
        sqlx::query("INSERT INTO profile_entries (user_id,slot,revision,payload) VALUES(?,?,?,?)
            ON CONFLICT(user_id,slot) DO UPDATE SET revision=excluded.revision,payload=excluded.payload")
            .bind(self.user_id).bind(slot).bind(entry.revision).bind(serde_json::to_string(&entry.value)?)
            .execute(&mut **tx).await?;
        if let ProfileValue::Guide {
            location,
            title,
            year,
            episodes,
        } = &entry.value
        {
            sqlx::query("INSERT INTO stream_catalogue(user_id,location,title,year,episodes) VALUES(?,?,?,?,?)
                ON CONFLICT(user_id,location) DO UPDATE SET title=excluded.title,
                year=COALESCE(excluded.year,year),episodes=CASE WHEN excluded.episodes='[]' THEN episodes ELSE excluded.episodes END")
                .bind(self.user_id).bind(location).bind(title).bind(year).bind(serde_json::to_string(episodes)?)
                .execute(&mut **tx).await?;
        }
        Ok(())
    }

    /// The caller can change its own preferences but cannot set a revision.
    pub async fn save_profile_values(&self, values: &[ProfileValue]) -> DbResult<()> {
        if values.len() > MAX_SLOTS {
            return Err(invalid());
        }
        let mut tx = self.write_tx().await?;
        let mut entries = self.stored_profile(&mut tx).await?;
        for value in values {
            let slot = value.slot()?;
            let old = entries.get(&slot);
            if old.is_some_and(|e| &e.value == value) {
                continue;
            }
            let entry = ProfileEntry {
                revision: old.map_or(1, |e| e.revision + 1),
                value: value.clone(),
            };
            self.put_entry(&mut tx, &slot, &entry).await?;
            entries.insert(slot, entry);
        }
        check(&entries.into_values().collect::<Vec<_>>(), true)?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn profile_subtitle(&self, location: &str) -> DbResult<Option<Option<ProfileTrack>>> {
        let slot = format!("subtitle/{}", catalogue_root(location));
        let raw: Option<String> =
            sqlx::query_scalar("SELECT payload FROM profile_entries WHERE user_id=? AND slot=?")
                .bind(self.user_id)
                .bind(slot)
                .fetch_optional(&self.pool)
                .await?;
        Ok(
            match raw
                .map(|s| serde_json::from_str::<ProfileValue>(&s))
                .transpose()?
            {
                Some(ProfileValue::Subtitle { choice, .. }) => Some(choice),
                _ => None,
            },
        )
    }

    async fn merge_entries(
        &self,
        tx: &mut Tx,
        incoming: &[ProfileEntry],
    ) -> DbResult<(usize, Vec<ProfileEntry>)> {
        let mut entries = self.stored_profile(tx).await?;
        let mut changed = 0;
        for entry in incoming {
            let slot = entry.value.slot()?;
            if let Some(old) = entries.get(&slot) {
                if entry == old {
                    continue;
                }
                // Independent Lamport counters. Equal revisions from two
                // offline writers converge regardless of arrival order.
                let order = |e: &ProfileEntry| -> DbResult<_> {
                    Ok((
                        e.revision,
                        e.value.priority(),
                        serde_json::to_string(&e.value)?,
                    ))
                };
                if order(old)? >= order(entry)? {
                    continue;
                }
            }
            self.put_entry(tx, &slot, entry).await?;
            entries.insert(slot, entry.clone());
            changed += 1;
        }
        let entries: Vec<_> = entries.into_values().collect();
        check(&entries, true)?;
        Ok((changed, entries))
    }

    pub async fn profile_batch(
        &self,
        server: &RemoteServer,
        decision: Option<&CatalogueDecision>,
        extended: bool,
    ) -> DbResult<ProfileBatch> {
        let progress = self
            .batch_with_limit(
                server,
                decision,
                if extended {
                    MAX_PROGRESS
                } else {
                    BASIC_PROGRESS
                },
            )
            .await?;
        if !extended {
            return Ok(ProfileBatch {
                progress,
                extended,
                entries: Vec::new(),
            });
        }
        let existing = self.profile_entries().await?;
        let mut wanted: HashSet<_> = progress
            .points
            .iter()
            .map(|p| catalogue_root(&p.location))
            .collect();
        for entry in &existing {
            if let ProfileValue::Queue {
                location,
                rank: Some(_),
            } = &entry.value
            {
                wanted.insert(catalogue_root(location));
            }
        }
        // Only include guides for played or queued titles. Browsing the
        // catalogue alone must not publish the user's viewing interests.
        let mut new = Vec::new();
        for guide in self.stream_activity().await?.catalogue {
            let item = guide.item;
            if !wanted.contains(item.location.as_str()) {
                continue;
            }
            let value = ProfileValue::Guide {
                location: item.location,
                title: item.title,
                year: item.year,
                episodes: guide.episodes,
            };
            if value.slot().is_ok() && !existing.iter().any(|e| e.value == value) {
                new.push(value);
            }
        }
        if !existing
            .iter()
            .any(|e| matches!(e.value, ProfileValue::Languages { .. }))
        {
            let settings = self.load_settings().await?;
            let value = ProfileValue::Languages {
                audio: settings.playback.audio_languages,
                subtitles: settings.subtitles.languages,
                auto_select: settings.subtitles.auto_select,
            };
            if value.slot().is_ok() && (value.priority() > 0 || !settings.subtitles.auto_select) {
                new.push(value);
            }
        }
        let entries = if new.is_empty() {
            existing
        } else {
            self.save_profile_values(&new).await?;
            self.profile_entries().await?
        };
        check(&entries, extended)?;
        Ok(ProfileBatch {
            progress,
            extended,
            entries,
        })
    }

    pub async fn exchange_profile(&self, batch: &ProfileBatch) -> DbResult<ProfileReply> {
        self.exchange_profile_with_change(batch)
            .await
            .map(|(reply, _)| reply)
    }

    pub async fn exchange_profile_with_change(
        &self,
        batch: &ProfileBatch,
    ) -> DbResult<(ProfileReply, bool)> {
        check(&batch.entries, batch.extended)?;
        let mut tx = self.write_tx().await?;
        let (points, progress_changed) = self
            .exchange_points(
                &mut tx,
                &batch.progress,
                if batch.extended {
                    MAX_PROGRESS
                } else {
                    BASIC_PROGRESS
                },
            )
            .await?;
        let (count, entries) = if batch.extended {
            self.merge_entries(&mut tx, &batch.entries).await?
        } else {
            (0, Vec::new())
        };
        tx.commit().await?;
        Ok((
            ProfileReply { points, entries },
            progress_changed || count > 0,
        ))
    }

    pub async fn accept_profile(
        &self,
        server: &RemoteServer,
        batch: &ProfileBatch,
        reply: &ProfileReply,
        decision: Option<&CatalogueDecision>,
    ) -> DbResult<CatalogueResult> {
        check(&reply.entries, batch.extended)?;
        let mut tx = self.write_tx().await?;
        let mut result = self
            .accept_points(
                &mut tx,
                server,
                &batch.progress,
                &reply.points,
                decision,
                if batch.extended {
                    MAX_PROGRESS
                } else {
                    BASIC_PROGRESS
                },
            )
            .await?;
        if batch.extended {
            result.changed += self.merge_entries(&mut tx, &reply.entries).await?.0;
        }
        tx.commit().await?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
