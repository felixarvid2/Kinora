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
        Ok(sqlx::query_as(
            "SELECT location, title, year, poster FROM saved_stream_titles
            WHERE user_id = ?1 AND (?2 IS NULL OR location = ?2)
            ORDER BY saved_at DESC, title COLLATE NOCASE",
        )
        .bind(self.user_id)
        .bind(location)
        .fetch_all(&self.pool)
        .await?)
    }

    /// One query for every season. A completed session survives a rewatch.
    /// The range [title + '/', title + '0') matches only the exact title's
    /// episodes, even for IDs with SQL wildcard characters.
    pub async fn stream_progress(&self, location: &str) -> DbResult<Vec<StreamProgress>> {
        validate(location)?;
        Ok(sqlx::query_as(
            "SELECT location, MAX(watched) AS watched, MAX(position_ms) AS position_ms,
                    MAX(duration_ms) AS duration_ms
             FROM (
                SELECT DISTINCT location, 1 AS watched, 0 AS position_ms, NULL AS duration_ms
                FROM watch_history WHERE user_id = ?1 AND completed = 1
                  AND (location = ?2 OR (location >= ?3 AND location < ?4))
                UNION ALL
                SELECT location, 0, position_ms, duration_ms FROM playback_positions
                WHERE user_id = ?1 AND position_ms > 0
                  AND (location = ?2 OR (location >= ?3 AND location < ?4))
             ) GROUP BY location",
        )
        .bind(self.user_id)
        .bind(location)
        .bind(format!("{location}/"))
        .bind(format!("{location}0"))
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PositionUpdate;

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
}
