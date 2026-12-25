//! Catalogue films and episodes explicitly added to the user's library.
use serde::{Deserialize, Serialize};

use crate::{Database, DbError, DbResult, now};

#[derive(Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct SavedStream {
    pub location: String,
    pub title: String,
    pub year: Option<i64>,
    pub poster: Option<String>,
    pub kind: String,
    pub quality: String,
    pub filename: String,
    /// Permanent link, or None to resolve the source again via the add-on.
    pub source: Option<String>,
}

impl Database {
    pub async fn save_stream(&self, stream: &SavedStream) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        self.save_stream_in(stream, &mut tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn save_stream_in(
        &self,
        stream: &SavedStream,
        conn: &mut sqlx::SqliteConnection,
    ) -> DbResult<()> {
        if !stream.location.starts_with("kinora-stream://v1/")
            || stream.title.trim().is_empty()
            || !matches!(stream.kind.as_str(), "torrent" | "direct")
            || stream.source.as_deref().is_some_and(|url| {
                !(url.starts_with("https://")
                    || (stream.kind == "torrent" && url.starts_with("magnet:?")))
            })
        {
            return Err(DbError::Invalid("invalid catalogue stream".into()));
        }
        sqlx::query(
            "INSERT INTO saved_streams (user_id, location, title, year, poster, kind, quality, filename, source, saved_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id, location) DO UPDATE SET
               title = excluded.title, year = excluded.year, poster = excluded.poster,
               kind = excluded.kind, quality = excluded.quality, filename = excluded.filename,
               source = excluded.source, saved_at = excluded.saved_at",
        )
        .bind(self.user_id)
        .bind(&stream.location)
        .bind(&stream.title)
        .bind(stream.year)
        .bind(&stream.poster)
        .bind(&stream.kind)
        .bind(&stream.quality)
        .bind(&stream.filename)
        .bind(&stream.source)
        .bind(now())
        .execute(conn)
        .await?;
        Ok(())
    }

    pub async fn saved_streams(&self, location: Option<&str>) -> DbResult<Vec<SavedStream>> {
        Ok(sqlx::query_as(
            "SELECT location, title, year, poster, kind, quality, filename, source
             FROM saved_streams WHERE user_id = ?1 AND (?2 IS NULL OR location = ?2)
             ORDER BY saved_at DESC, title COLLATE NOCASE",
        )
        .bind(self.user_id)
        .bind(location)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn remove_saved_stream(&self, location: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM saved_streams WHERE user_id = ? AND location = ?")
            .bind(self.user_id)
            .bind(location)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PositionUpdate;

    #[tokio::test]
    async fn bookmarks_survive_restart_and_source_changes_without_touching_progress() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let db = Database::open(&path).await.unwrap();
        let mut film = SavedStream {
            location: "kinora-stream://v1/addon/movie/1".into(),
            title: "The General".into(),
            year: Some(1926),
            poster: None,
            kind: "torrent".into(),
            quality: "720p".into(),
            filename: "film.mp4".into(),
            source: Some("magnet:?xt=urn:btih:0123456789012345678901234567890123456789".into()),
        };
        db.save_stream(&film).await.unwrap();
        let other = db.create_user("test", "hash", false).await.unwrap();
        assert!(
            db.for_user(other.id)
                .saved_streams(None)
                .await
                .unwrap()
                .is_empty()
        );
        db.pool().close().await;
        let db = Database::open(&path).await.unwrap();
        let saved = db.saved_streams(None).await.unwrap();
        assert_eq!(saved[0].source, film.source);
        film.kind = "direct".into();
        film.source = Some("https://archive.org/download/movie/film.mp4".into());
        db.save_stream(&film).await.unwrap();
        assert_eq!(db.saved_streams(None).await.unwrap().len(), 1);
        assert_eq!(
            db.saved_streams(Some(&film.location)).await.unwrap()[0].source,
            film.source
        );
        db.save_position(&PositionUpdate {
            location: &film.location,
            position_ms: 1740000,
            ..Default::default()
        })
        .await
        .unwrap();
        db.remove_saved_stream(&film.location).await.unwrap();
        assert!(db.saved_streams(None).await.unwrap().is_empty());
        assert_eq!(
            db.get_position(&film.location)
                .await
                .unwrap()
                .unwrap()
                .position_ms,
            1740000
        );
        film.source = Some("http://127.0.0.1:1234/t/token/0/0/file".into());
        assert!(db.save_stream(&film).await.is_err());
    }
}
