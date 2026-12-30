//! Only the public part of a programme crosses into the system launcher.
//! Resolve an opaque link by rebuilding the active profile's current list.

use crate::{AppState, CommandError, CommandResult};
use kinora_db::{Database, TvVideo, catalogue_root, portable_catalogue_key, valid_title};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Debug)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Action {
    Library {
        id: i64,
        file: Option<i64>,
    },
    Stream {
        location: String,
        title: String,
        position: i64,
    },
}

#[derive(Serialize, Debug)]
pub struct Program {
    pub id: String,
    title: String,
    kind: &'static str,
    position: i64,
    duration: i64,
    engaged: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    season: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    episode: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    poster: Option<String>,
    #[serde(skip)]
    pub action: Action,
}

fn underway(position: i64, duration: i64, episode: bool) -> bool {
    if !(1..=i32::MAX as i64).contains(&duration) {
        return false;
    }
    let started = if episode {
        120_000
    } else {
        (duration * 3 / 100).min(120_000)
    };
    position > started && position < duration - (duration / 10).min(180_000)
}

fn id(salt: &str, action: &Action) -> String {
    let mut hash = Sha256::new();
    hash.update(salt);
    match action {
        Action::Library { id, file } => hash.update(format!("local/{id}/{file:?}")),
        Action::Stream { location, .. } => hash.update(location),
    }
    format!("{:x}", hash.finalize())[..32].to_owned()
}

fn local(v: TvVideo, salt: &str) -> Option<Program> {
    let kind = if v.file.is_none() && v.episode.is_some() {
        if v.added > v.engaged { "new" } else { "next" }
    } else if underway(v.position, v.duration, v.episode.is_some()) {
        "continue"
    } else {
        return None;
    };
    let action = Action::Library {
        id: v.id,
        file: v.file,
    };
    Some(Program {
        id: id(salt, &action),
        title: v.title,
        kind,
        position: v.position,
        duration: v.duration,
        engaged: v.engaged.saturating_mul(1000),
        season: v.season,
        episode: v.episode,
        poster: None,
        action,
    })
}

/// No provider credentials or private add-on identity. Only external catalogue
/// identities already approved by Kinora for syncing between devices.
async fn streams(db: &Database, salt: &str, images: bool) -> CommandResult<Vec<Program>> {
    let activity = db.stream_activity().await?;
    if activity.playback.is_empty() {
        return Ok(vec![]);
    }
    let catalogue: HashMap<_, _> = activity
        .catalogue
        .iter()
        .map(|c| (c.item.location.as_str(), c))
        .collect();
    let progress = db.in_progress(120).await?;
    let history = db.recent_history(200).await?;
    let watched: HashSet<_> = activity
        .playback
        .iter()
        .filter(|r| r.watched)
        .map(|r| r.location.as_str())
        .collect();
    let mut rows = vec![];
    let mut series = HashSet::new();
    for row in &activity.playback {
        if !portable_catalogue_key(&row.location) {
            continue;
        }
        let root = catalogue_root(&row.location);
        let Some(meta) = catalogue.get(root) else {
            continue;
        };
        let coordinates = row
            .location
            .strip_prefix(root)
            .and_then(|s| s.strip_prefix('/'))
            .and_then(|s| s.split_once('/'))
            .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)));
        if series.contains(root) {
            continue;
        }
        let (location, episode, position, duration, engaged, kind) = if underway(
            row.position_ms,
            row.duration_ms.unwrap_or_default(),
            coordinates.is_some(),
        ) {
            let Some(point) = progress.iter().find(|p| p.location == row.location) else {
                continue;
            };
            (
                row.location.clone(),
                coordinates,
                row.position_ms,
                row.duration_ms.unwrap_or_default(),
                point.updated_at,
                "continue",
            )
        } else if let Some(previous) = coordinates.filter(|_| row.watched) {
            let Some(watch) = history.iter().find(|h| {
                h.location == row.location
                    && h.completed
                    && h.position_ms.is_some_and(|p| p > 120_000)
            }) else {
                continue;
            };
            // An older episode must not resurrect a completed series.
            series.insert(root);
            let Some(&(s, e)) = meta
                .episodes
                .iter()
                .filter(|&&(s, e)| {
                    (s, e) > previous && !watched.contains(format!("{root}/{s}/{e}").as_str())
                })
                .min()
            else {
                continue;
            };
            (
                format!("{root}/{s}/{e}"),
                Some((s, e)),
                0,
                0,
                watch.ended_at.unwrap_or(watch.started_at),
                "next",
            )
        } else {
            continue;
        };
        series.insert(root);
        let title = meta.item.title.clone();
        let action = Action::Stream {
            location,
            title: title.clone(),
            position,
        };
        rows.push(Program {
            id: id(salt, &action),
            title,
            kind,
            position,
            duration,
            engaged: engaged.saturating_mul(1000),
            season: episode.map(|(s, _)| i64::from(s)),
            episode: episode.map(|(_, e)| i64::from(e)),
            poster: meta.item.poster.clone().filter(|p| {
                images
                    && p.len() <= 512
                    && (p.starts_with("https://images.metahub.space/poster/")
                        || p.starts_with("https://image.tmdb.org/t/p/")
                        || p.starts_with("https://archive.org/services/img/"))
                    && p.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/:._-".contains(&c))
            }),
            action,
        });
        if rows.len() == 12 {
            break;
        }
    }
    Ok(rows)
}

async fn collect(db: &Database, salt: &str, images: bool) -> CommandResult<Vec<Program>> {
    let mut rows = streams(db, salt, images).await?;
    rows.extend(
        db.tv_videos()
            .await?
            .into_iter()
            .filter_map(|v| local(v, salt)),
    );
    rows.sort_by_key(|r| std::cmp::Reverse((r.engaged, r.kind == "continue")));
    let mut seen = HashSet::new();
    rows.retain(|r| {
        valid_title(&r.title)
            && r.title.encode_utf16().count() <= 160
            && r.episode.is_some() == r.season.is_some()
            && r.season.is_none_or(|n| (0..=65535).contains(&n))
            && r.episode.is_none_or(|n| (0..=65535).contains(&n))
            && r.engaged > 0
            && (0..=i32::MAX as i64).contains(&r.duration)
            && seen.insert((r.episode.is_some(), r.title.trim().to_lowercase()))
    });
    rows.truncate(12);
    Ok(rows)
}

pub async fn current(state: &AppState) -> CommandResult<Vec<Program>> {
    let images = {
        let s = state.settings.read().await;
        if !s.interface.tv_watch_next {
            return Ok(vec![]);
        }
        s.metadata.online_lookup
    };
    let file = state.paths.root().join("tv-home-id");
    let salt = match tokio::fs::read_to_string(&file).await {
        Ok(salt) if salt.len() >= 32 => salt,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let salt = kinora_network::new_reference() + &kinora_network::new_reference();
            tokio::fs::write(&file, &salt)
                .await
                .map_err(|e| CommandError::Internal(e.to_string()))?;
            salt
        }
        _ => return Err(CommandError::Internal("TV profile key unavailable".into())),
    };
    collect(&state.db, &salt, images).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinora_db::{PositionUpdate, StreamCatalogueEntry, StreamTitle};

    #[test]
    fn launcher_thresholds_and_credits() {
        assert!(!underway(119_999, 3_600_000, true));
        assert!(underway(121_000, 3_600_000, true));
        assert!(!underway(3_421_000, 3_600_000, true));
        assert!(underway(60_000, 1_800_000, false));
        assert!(!underway(0, 0, false));
    }

    #[tokio::test]
    async fn tv_home_carries_one_opaque_episode_and_follows_completion() {
        let db = Database::open_in_memory().await.unwrap();
        let root = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
        let mk = |poster: &str| StreamCatalogueEntry {
            item: StreamTitle {
                location: root.into(),
                title: "The Coast".into(),
                year: None,
                poster: Some(poster.into()),
            },
            episodes: vec![(1, 1), (1, 2), (1, 3)],
        };
        db.remember_stream_catalogue(&mk("https://example.test/secret?token=never"))
            .await
            .unwrap();
        let location = format!("{root}/1/1");
        let entry = db
            .start_history(&location, Some("/secret/path"))
            .await
            .unwrap();
        db.save_position(&PositionUpdate {
            location: &location,
            position_ms: 1_740_000,
            duration_ms: Some(3_600_000),
            ..Default::default()
        })
        .await
        .unwrap();
        let a = collect(&db, "one", true).await.unwrap();
        let b = collect(&db, "two", true).await.unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].position, 1_740_000);
        assert_eq!(a[0].id.len(), 32);
        assert_ne!(a[0].id, b[0].id);
        let output = serde_json::to_string(&a).unwrap();
        assert!(
            !output.contains("secret") && !output.contains(root) && !output.contains("tt1234567")
        );
        db.clear_position(&location).await.unwrap();
        db.finish_history(entry, 3_500_000, Some(3_600_000), true, None)
            .await
            .unwrap();
        let next = collect(&db, "one", true).await.unwrap();
        assert_eq!(next[0].episode, Some(2));
        assert_eq!(next[0].kind, "next");
        assert_ne!(a[0].id, next[0].id);
        db.set_stream_watched(root, &[(1, 2), (1, 3)], true)
            .await
            .unwrap();
        assert!(collect(&db, "one", true).await.unwrap().is_empty());
    }
}
