//! Offline copies of items on Kinora servers.

use serde::Serialize;

use crate::{Database, DbError, DbResult, now};

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: i64,
    pub server_id: i64,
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

const COLUMNS: &str = "id, server_id, item_id, title, subtitle, kind, poster, path, size_bytes, \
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

    pub async fn list_downloads(&self) -> DbResult<Vec<Download>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads ORDER BY created_at DESC, id DESC"
        )))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_download(&self, id: i64) -> DbResult<Download> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("download", id))
    }

    /// The finished download stored at `path` (relative to the data folder).
    pub async fn download_at(&self, path: &str) -> DbResult<Option<Download>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM downloads WHERE path = ? AND status = 'done'"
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
        sqlx::query("DELETE FROM downloads WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(d)
    }
}
