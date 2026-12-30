//! Per-user links to film and series pages, and progress across encodes.
use serde::{Deserialize, Serialize};

use crate::{Database, DbError, DbResult, now};

#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub struct StreamTitle {
    pub location: String,
    pub title: String,
    pub year: Option<i64>,
    pub poster: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StreamProgress {
    pub location: String,
    pub watched: bool,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
}

fn validate(location: &str) -> DbResult<()> {
    let parts: Vec<_> = location
        .strip_prefix("kinora-stream://v1/")
        .unwrap_or_default()
        .split('/')
        .collect();
    match parts.as_slice() {
        [provider, "movie" | "series", id] if !provider.is_empty() && !id.is_empty() => Ok(()),
        _ => Err(DbError::Invalid("invalid stream title".into())),
    }
}

impl Database {
    pub async fn set_stream_title(&self, item: &StreamTitle, saved: bool) -> DbResult<()> {
        validate(&item.location)?;
        if !saved {
            sqlx::query("DELETE FROM saved_stream_titles WHERE user_id = ? AND location = ?")
                .bind(self.user_id)
                .bind(&item.location)
                .execute(&self.pool)
                .await?;
            return Ok(());
        }
        if item.title.trim().is_empty() {
            return Err(DbError::Invalid("missing stream title".into()));
        }
        sqlx::query(
            "INSERT INTO saved_stream_titles (user_id, location, title, year, poster, saved_at)
            VALUES (?, ?, ?, ?, ?, ?)
            ON CONFLICT(user_id, location) DO UPDATE SET title=excluded.title,
            year=excluded.year, poster=excluded.poster, saved_at=excluded.saved_at",
        )
        .bind(self.user_id)
        .bind(&item.location)
        .bind(&item.title)
        .bind(item.year)
        .bind(&item.poster)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn stream_titles(&self, location: Option<&str>) -> DbResult<Vec<StreamTitle>> {
        // The save button only needs this title. Keep its composite key
        // lookup separate from loading and sorting the whole library.
        if let Some(key) = location {
            return Ok(sqlx::query_as(
                "SELECT location, title, year, poster FROM saved_stream_titles
                 WHERE user_id = ?1 AND location = ?2",
            )
            .bind(self.user_id)
            .bind(key)
            .fetch_all(&self.pool)
            .await?);
        }
        Ok(sqlx::query_as(
            "SELECT location, title, year, poster FROM saved_stream_titles
            WHERE user_id = ?1
            ORDER BY saved_at DESC, title COLLATE NOCASE",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// One query for every season. A completed session survives a rewatch.
    /// Bound both index walks by [title, title + '0'). Within that range
    /// accept the exact title and its '/' children, excluding near matches
    /// such as 'title-extra'. A top-level OR can scan all watched titles.
    pub async fn stream_progress(&self, location: &str) -> DbResult<Vec<StreamProgress>> {
        validate(location)?;
        Ok(sqlx::query_as(
            "SELECT location, MAX(watched) AS watched, MAX(position_ms) AS position_ms,
                    MAX(duration_ms) AS duration_ms
             FROM (
                SELECT DISTINCT location, 1 AS watched, 0 AS position_ms, NULL AS duration_ms, 0 AS stamp
                FROM watch_history WHERE user_id = ?1 AND completed = 1
                  AND location >= ?2 AND location < ?4 AND (location = ?2 OR location >= ?3)
                UNION ALL
                SELECT location, 0, position_ms, duration_ms, updated_at FROM playback_positions
                WHERE user_id = ?1 AND position_ms > 0
                  AND location >= ?2 AND location < ?4 AND (location = ?2 OR location >= ?3)
             ) GROUP BY location ORDER BY MAX(stamp) DESC, location",
        )
        .bind(self.user_id)
        .bind(location)
        .bind(format!("{location}/"))
        .bind(format!("{location}0"))
        .fetch_all(&self.pool)
        .await?)
    }
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StreamActivityRow {
    pub location: String,
    pub title: Option<String>,
    pub watched: bool,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
}

#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub struct StreamCatalogueEntry {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub item: StreamTitle,
    #[sqlx(json)]
    pub episodes: Vec<(u32, u32)>,
}

#[derive(Serialize)]
pub struct StreamActivity {
    pub playback: Vec<StreamActivityRow>,
    pub catalogue: Vec<StreamCatalogueEntry>,
}

impl Database {
    /// Apply a whole season atomically. Keep history and saved sources even
    /// when a viewer changes their mind about completion.
    pub async fn set_stream_watched(
        &self,
        series: &str,
        episodes: &[(u32, u32)],
        watched: bool,
    ) -> DbResult<()> {
        validate(series)?;
        if series.split('/').nth(4) != Some("series")
            || episodes.is_empty()
            || episodes.len() > 10000
        {
            return Err(DbError::Invalid("invalid series or episode list".into()));
        }
        let mut tx = self.write_tx().await?;
        let stamp = now();
        for (season, number) in episodes {
            let location = format!("{series}/{season}/{number}");
            // Increment from the last observed generation, not wall-clock
            // time. Break simultaneous mark ties consistently on all peers.
            sqlx::query(
                "INSERT INTO catalogue_marks(user_id,location,mark,updated_at)
                VALUES(?1,?2,2+?3,?4)
                ON CONFLICT(user_id,location) DO UPDATE SET mark=(mark/2+1)*2+?3,updated_at=?4",
            )
            .bind(self.user_id)
            .bind(&location)
            .bind(watched)
            .bind(stamp)
            .execute(&mut *tx)
            .await?;
            if watched {
                sqlx::query(
                    "INSERT INTO watch_history (user_id, location, started_at, ended_at, completed)
                    SELECT ?1, ?2, ?3, ?3, 1 WHERE NOT EXISTS
                    (SELECT 1 FROM watch_history WHERE user_id=?1 AND location=?2 AND completed=1)",
                )
                .bind(self.user_id)
                .bind(&location)
                .bind(stamp)
                .execute(&mut *tx)
                .await?;
                sqlx::query("UPDATE playback_positions SET position_ms=0, updated_at=? WHERE user_id=? AND location=?")
                    .bind(stamp).bind(self.user_id).bind(&location).execute(&mut *tx).await?;
            } else {
                sqlx::query("UPDATE playback_positions SET position_ms=0, updated_at=? WHERE user_id=? AND location=?")
                    .bind(stamp).bind(self.user_id).bind(&location).execute(&mut *tx).await?;
                sqlx::query("UPDATE watch_history SET completed=0 WHERE user_id=? AND location=? AND completed=1")
                    .bind(self.user_id).bind(&location).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Update the known episode list independently of the user's bookmarks.
    pub async fn remember_stream_catalogue(&self, entry: &StreamCatalogueEntry) -> DbResult<()> {
        let item = &entry.item;
        validate(&item.location)?;
        if item.title.trim().is_empty() {
            return Err(DbError::Invalid("missing stream title".into()));
        }
        sqlx::query(
            "INSERT INTO stream_catalogue (user_id, location, title, year, poster, episodes)
            VALUES (?, ?, ?, ?, ?, ?)
            ON CONFLICT(user_id, location) DO UPDATE SET title=excluded.title,
            year=COALESCE(excluded.year, year), poster=COALESCE(excluded.poster, poster),
            episodes=CASE WHEN excluded.episodes = '[]' THEN episodes ELSE excluded.episodes END",
        )
        .bind(self.user_id)
        .bind(&item.location)
        .bind(&item.title)
        .bind(item.year)
        .bind(&item.poster)
        .bind(serde_json::to_string(&entry.episodes)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Include completed episodes beyond the Recent list. A saved position
    /// also covers rewatching a previously completed film or episode.
    pub async fn stream_activity(&self) -> DbResult<StreamActivity> {
        let playback = sqlx::query_as(
            "WITH activity AS (
                SELECT location, 0 AS watched, position_ms, duration_ms, updated_at AS stamp
                FROM playback_positions WHERE user_id = ?1 AND position_ms > 0
                    AND location GLOB 'kinora-stream://v1/*'
                UNION ALL
                SELECT location, 1, 0, NULL, started_at FROM watch_history
                WHERE user_id = ?1 AND completed = 1 AND location GLOB 'kinora-stream://v1/*/series/*'
            )
            SELECT a.location, MAX(a.watched) AS watched, MAX(a.position_ms) AS position_ms,
                MAX(a.duration_ms) AS duration_ms,
                (SELECT h.title FROM watch_history h WHERE h.user_id = ?1
                 AND h.location = a.location AND h.title IS NOT NULL ORDER BY h.id DESC LIMIT 1) AS title
            FROM activity a GROUP BY a.location ORDER BY MAX(a.stamp) DESC, a.location",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        let catalogue = sqlx::query_as(
            "SELECT location, title, year, poster, episodes FROM stream_catalogue WHERE user_id = ?",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(StreamActivity {
            playback,
            catalogue,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PositionUpdate;

    #[tokio::test]
    async fn suggest_the_most_recent_unfinished_episode_first() {
        let db = Database::open_in_memory().await.unwrap();
        let series = "kinora-stream://v1/demo/series/42";
        for (number, stamp) in [(1, 100), (3, 150), (2, 200)] {
            let location = format!("{series}/1/{number}");
            db.save_position(&PositionUpdate {
                location: &location,
                position_ms: 1740000,
                duration_ms: Some(3600000),
                ..Default::default()
            })
            .await
            .unwrap();
            sqlx::query("UPDATE playback_positions SET updated_at=? WHERE location=?")
                .bind(stamp)
                .bind(&location)
                .execute(db.pool())
                .await
                .unwrap();
        }
        let progress = db.stream_progress(series).await.unwrap();
        assert_eq!(progress[0].location, format!("{series}/1/2"));
        assert_eq!(progress[1].location, format!("{series}/1/3"));
        assert_eq!(progress[2].location, format!("{series}/1/1"));
    }

    #[tokio::test]
    async fn edits_one_episode_or_a_season_only_for_the_current_profile() {
        let db = Database::open_in_memory().await.unwrap();
        let series = "kinora-stream://v1/demo/series/42";
        let key = format!("{series}/1/1");
        db.save_position(&crate::PositionUpdate {
            location: &key,
            position_ms: 74000,
            ..Default::default()
        })
        .await
        .unwrap();
        db.set_stream_watched(series, &[(1, 1), (1, 2), (1, 1)], true)
            .await
            .unwrap();
        assert_eq!(db.all_history().await.unwrap().len(), 2);
        assert!(
            db.stream_progress(series)
                .await
                .unwrap()
                .iter()
                .all(|p| p.watched && p.position_ms == 0)
        );
        assert!(
            db.for_user(42)
                .stream_progress(series)
                .await
                .unwrap()
                .is_empty()
        );
        db.set_stream_watched(series, &[(1, 2)], false)
            .await
            .unwrap();
        assert_eq!(db.stream_progress(series).await.unwrap().len(), 1);
        assert_eq!(db.all_history().await.unwrap().len(), 2);
        assert!(
            db.set_stream_watched("kinora-stream://v1/demo/movie/42", &[(1, 1)], true)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn whole_series_link_and_history_survive_reopening_and_removing_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let db = Database::open(&path).await.unwrap();
        let title = StreamTitle {
            location: "kinora-stream://v1/addon/series/test%3A_1".into(),
            title: "Series".into(),
            year: Some(2026),
            poster: None,
        };
        let key = &title.location;
        db.set_stream_title(&title, true).await.unwrap();
        db.set_stream_title(&title, true).await.unwrap();
        let first = format!("{key}/1/1");
        let second = format!("{key}/2/1");
        let history = db.start_history(&first, None).await.unwrap();
        db.finish_history(history, 100, Some(100), true, None)
            .await
            .unwrap();
        for other in [
            &second,
            &format!("{key}-extra/1/1"),
            &format!("{key}0/1/1"),
            &key.replace("%3A_", "xxx3Ab"),
        ] {
            db.save_position(&PositionUpdate {
                location: other,
                position_ms: 12345,
                duration_ms: Some(54321),
                ..Default::default()
            })
            .await
            .unwrap();
        }
        let other = db.for_user(db.create_user("test", "hash", false).await.unwrap().id);
        assert!(other.stream_titles(None).await.unwrap().is_empty());
        assert!(other.stream_progress(key).await.unwrap().is_empty());
        drop(other);
        drop(db);
        let db = Database::open(&path).await.unwrap();
        assert_eq!(db.stream_titles(None).await.unwrap().len(), 1);
        assert_eq!(db.stream_titles(Some(key)).await.unwrap().len(), 1);
        assert!(db.stream_titles(Some(&first)).await.unwrap().is_empty());
        db.set_stream_title(&title, false).await.unwrap();
        assert!(db.stream_titles(None).await.unwrap().is_empty());
        let progress = db.stream_progress(key).await.unwrap();
        assert_eq!(progress.len(), 2);
        assert!(
            progress
                .iter()
                .any(|p| p.location == first && p.watched && p.position_ms == 0)
        );
        assert!(progress.iter().any(|p| p.location == second
            && !p.watched
            && p.position_ms == 12345
            && p.duration_ms == Some(54321)));
        assert!(db.stream_progress(&first).await.is_err());
    }
    #[tokio::test]
    async fn activity_keeps_progress_and_catalogue_separate_from_bookmarks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let db = Database::open(&path).await.unwrap();
        let series = "kinora-stream://v1/demo/series/42";
        let movie = "kinora-stream://v1/demo/movie/42";
        let episode = format!("{series}/1/1");
        for key in [&episode[..], movie, "/tmp/local.mp4"] {
            let id = db.start_history(key, Some("Legacy title")).await.unwrap();
            db.finish_history(id, 5000, Some(5000), true, None)
                .await
                .unwrap();
        }
        let progress = db.stream_progress(movie).await.unwrap();
        assert_eq!(progress.len(), 1);
        assert_eq!(progress[0].location, movie);
        assert!(progress[0].watched);
        let mut entry = StreamCatalogueEntry {
            item: StreamTitle {
                location: series.into(),
                title: "Series".into(),
                year: Some(2024),
                poster: None,
            },
            episodes: vec![(1, 1), (2, 1)],
        };
        db.remember_stream_catalogue(&entry).await.unwrap();
        entry.episodes.clear();
        db.remember_stream_catalogue(&entry).await.unwrap();
        let other = db.for_user(db.create_user("test", "hash", false).await.unwrap().id);
        let empty = other.stream_activity().await.unwrap();
        assert!(empty.catalogue.is_empty() && empty.playback.is_empty());
        drop(other);
        drop(db);
        let db = Database::open(&path).await.unwrap();
        let activity = db.stream_activity().await.unwrap();
        assert_eq!(activity.playback.len(), 1);
        assert!(activity.playback[0].watched);
        assert_eq!(activity.playback[0].title.as_deref(), Some("Legacy title"));
        assert_eq!(activity.catalogue[0].episodes, [(1, 1), (2, 1)]);
        assert!(db.stream_titles(None).await.unwrap().is_empty());
        db.save_position(&PositionUpdate {
            location: movie,
            position_ms: 1740000,
            duration_ms: Some(3200000),
            ..Default::default()
        })
        .await
        .unwrap();
        let rows = db.stream_activity().await.unwrap().playback;
        assert!(
            rows.iter()
                .any(|r| r.location == movie && r.position_ms == 1740000)
        );
        db.clear_position(movie).await.unwrap();
        assert_eq!(db.stream_activity().await.unwrap().playback.len(), 1);
    }
}
