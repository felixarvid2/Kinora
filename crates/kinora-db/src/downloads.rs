//! Offline copies of catalogue streams and Kinora server items.

use serde::Serialize;

use crate::{Database, DbError, DbResult, SavedStream, now};

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub travel: bool,
    pub id: i64,
    /// Zero for a catalogue stream.
    pub server_id: i64,
    pub stream_location: Option<String>,
    pub stream_kind: Option<String>,
    #[serde(skip)]
    pub stream_source: Option<String>,
    pub stream_filename: Option<String>,
    pub item_id: i64,
    pub title: String,
    pub subtitle: Option<String>,
    pub kind: String,
    /// Relative to the data folder.
    pub poster: Option<String>,
    /// Relative to the data folder; `.part` is appended while downloading.
    pub path: String,
    pub size_bytes: Option<i64>,
    pub received_bytes: i64,
    /// `queued`, `downloading`, `paused`, `done` or `failed`.
    pub status: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub completed_at: Option<i64>,
    /// The height of a smaller copy; `None` for the original file.
    pub max_height: Option<i64>,
    /// 0..1 for smaller copies (their size is not known in advance).
    pub progress: Option<f64>,
}

/// What a new download records.
#[derive(Debug, Clone)]
pub struct NewDownload<'a> {
    pub server_id: i64,
    pub item_id: i64,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub kind: &'a str,
    pub poster: Option<&'a str>,
    pub path: &'a str,
    pub max_height: Option<i64>,
}

const COLUMNS: &str = "travel, id, COALESCE(server_id, 0) as server_id, stream_location, stream_kind, stream_source, stream_filename, item_id, title, subtitle, kind, poster, path, size_bytes, \
    received_bytes, status, error, created_at, completed_at, max_height, progress";

impl Database {
    pub async fn add_download(&self, d: &NewDownload<'_>) -> DbResult<Download> {
        let taken: Option<i64> =
            sqlx::query_scalar("SELECT id FROM downloads WHERE server_id = ? AND item_id = ?")
                .bind(d.server_id)
                .bind(d.item_id)
                .fetch_optional(&self.pool)
                .await?;
        if taken.is_some() {
            return Err(DbError::Invalid(format!(
                "{} is already downloaded or downloading",
                d.title
            )));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO downloads (server_id, item_id, title, subtitle, kind, poster, path, max_height, status, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'queued', ?) RETURNING id",
        )
        .bind(d.server_id)
        .bind(d.item_id)
        .bind(d.title)
        .bind(d.subtitle)
        .bind(d.kind)
        .bind(d.poster)
        .bind(d.path)
        .bind(d.max_height)
        .bind(now())
        .fetch_one(&self.pool)
        .await?;
        self.get_download(id).await
    }

    /// Save a bookmark and queue the offline copy together. The destination
    /// is generated locally, never taken from a provider's filename.
    pub async fn add_stream_download(&self, stream: &SavedStream) -> DbResult<Download> {
        self.queue_stream_copy(stream, false).await
    }

    pub async fn queue_stream_copy(
        &self,
        stream: &SavedStream,
        travel: bool,
    ) -> DbResult<Download> {
        let ext = stream
            .filename
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .filter(|ext| {
                matches!(
                    ext.as_str(),
                    "mkv" | "mp4" | "m4v" | "mov" | "avi" | "webm" | "ts" | "mpg" | "mpeg" | "ogv"
                )
            })
            .unwrap_or_else(|| "video".into());
        let kind = if stream.location.starts_with("kinora-stream://v1/")
            && stream.location.split('/').nth(4) == Some("series")
        {
            "episode"
        } else {
            "movie"
        };
        let mut tx = self.write_tx().await?;
        if travel {
            if kind != "episode"
                || !crate::portable_catalogue_key(&stream.location)
                || !matches!(stream.kind.as_str(), "direct" | "torrent")
                || stream.source.is_none()
            {
                return Err(DbError::Invalid("invalid travel episode".into()));
            }
        } else {
            self.save_stream_in(stream, &mut tx).await?;
        }
        let id: Option<i64> = sqlx::query_scalar(
            "INSERT INTO downloads (user_id, item_id, title, subtitle, kind, path, status, created_at,
               stream_location, stream_source, stream_filename, stream_kind, travel)
             VALUES (?, 0, ?, ?, ?, 'downloads/streams/' || lower(hex(randomblob(16))) || '.' || ?,
               'queued', ?, ?, ?, ?, ?, ?)
             ON CONFLICT(user_id, stream_location) DO NOTHING RETURNING id",
        )
        .bind(self.user_id).bind(&stream.title).bind(&stream.quality).bind(kind).bind(ext).bind(now())
        .bind(&stream.location).bind(&stream.source).bind(&stream.filename).bind(&stream.kind).bind(travel)
        .fetch_optional(&mut *tx).await?;
        let id = id.ok_or_else(|| DbError::Invalid("This title is already in Downloads".into()))?;
        tx.commit().await?;
        self.get_download(id).await
    }

    pub async fn list_downloads(&self) -> DbResult<Vec<Download>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads WHERE user_id IS NULL OR user_id = ? ORDER BY created_at DESC, id DESC"
        )))
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_download(&self, id: i64) -> DbResult<Download> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads WHERE id = ? AND (user_id IS NULL OR user_id = ?)"
        )))
        .bind(id)
        .bind(self.user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("download", id))
    }

    /// The finished download stored at `path` (relative to the data folder).
    pub async fn download_at(&self, path: &str) -> DbResult<Option<Download>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads WHERE path = ? AND status = 'done' AND server_id IS NOT NULL"
        )))
        .bind(path)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn downloads_of_server(&self, server_id: i64) -> DbResult<Vec<Download>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads WHERE server_id = ?"
        )))
        .bind(server_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Record progress (and the total size, once known).
    pub async fn set_download_progress(
        &self,
        id: i64,
        received: i64,
        size: Option<i64>,
    ) -> DbResult<()> {
        sqlx::query(
            "UPDATE downloads SET received_bytes = ?, size_bytes = COALESCE(?, size_bytes) WHERE id = ?",
        )
        .bind(received)
        .bind(size)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record progress of a smaller copy (0..1) and the bytes written.
    pub async fn set_download_fraction(
        &self,
        id: i64,
        fraction: f64,
        written: i64,
    ) -> DbResult<()> {
        sqlx::query("UPDATE downloads SET progress = ?, received_bytes = ? WHERE id = ?")
            .bind(fraction.clamp(0.0, 1.0))
            .bind(written)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Change the state; `done` also records when it finished.
    pub async fn set_download_status(
        &self,
        id: i64,
        status: &str,
        error: Option<&str>,
    ) -> DbResult<()> {
        if !matches!(
            status,
            "queued" | "downloading" | "paused" | "done" | "failed"
        ) {
            return Err(DbError::Invalid(format!(
                "unknown download status {status}"
            )));
        }
        sqlx::query(
            "UPDATE downloads SET status = ?, error = ?,
                    completed_at = CASE WHEN ? = 'done' THEN ? ELSE completed_at END
             WHERE id = ?",
        )
        .bind(status)
        .bind(error)
        .bind(status)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Downloads that were running when the app last stopped become
    /// paused, to be resumed by the user.
    pub async fn pause_interrupted_downloads(&self) -> DbResult<u64> {
        Ok(sqlx::query(
            "UPDATE downloads SET status = 'paused' WHERE status IN ('queued', 'downloading')",
        )
        .execute(&self.pool)
        .await?
        .rows_affected())
    }

    pub async fn remove_download(&self, id: i64) -> DbResult<Download> {
        let d = self.get_download(id).await?;
        sqlx::query("DELETE FROM downloads WHERE id = ? AND (user_id IS NULL OR user_id = ?)")
            .bind(id)
            .bind(self.user_id)
            .execute(&self.pool)
            .await?;
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stream_copy_is_private_unique_and_independent_of_bookmark() {
        let db = Database::open_in_memory().await.unwrap();
        let mut stream = SavedStream {
            location: "kinora-stream://v1/test/series/show/2/1".into(),
            title: "Test".into(),
            year: None,
            quality: "720p".into(),
            kind: "torrent".into(),
            poster: None,
            filename: "../../file.mkv".into(),
            source: Some("magnet:?xt=urn:btih:0123456789012345678901234567890123456789".into()),
        };
        let d = db.add_stream_download(&stream).await.unwrap();
        assert_eq!(d.kind, "episode");
        assert!(!d.travel);
        assert_eq!(d.stream_source, stream.source);
        assert!(
            d.path.starts_with("downloads/streams/")
                && d.path.ends_with(".mkv")
                && !d.path.contains("..")
        );
        assert!(!serde_json::to_string(&d).unwrap().contains("magnet:"));
        stream.quality = "4K".into();
        assert!(db.add_stream_download(&stream).await.is_err());
        assert_eq!(db.saved_streams(None).await.unwrap()[0].quality, "720p");
        assert!(db.for_user(2).list_downloads().await.unwrap().is_empty());
        assert!(db.for_user(2).get_download(d.id).await.is_err());
        db.pause_interrupted_downloads().await.unwrap();
        assert_eq!(db.get_download(d.id).await.unwrap().status, "paused");
        db.remove_saved_stream(&stream.location).await.unwrap();
        assert_eq!(db.list_downloads().await.unwrap().len(), 1);
        db.remove_download(d.id).await.unwrap();
        assert!(db.list_downloads().await.unwrap().is_empty());
        stream.location = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/2/2".into();
        let travel = db.queue_stream_copy(&stream, true).await.unwrap();
        assert!(travel.travel);
        assert!(db.for_user(2).remove_download(travel.id).await.is_err());
        assert!(db.get_download(travel.id).await.unwrap().travel);
        assert!(db.saved_streams(None).await.unwrap().is_empty());
    }
}
