//! Kinora media servers the desktop app is signed in to.

use serde::Serialize;

use crate::{Database, DbError, DbResult, now};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RemoteServer {
    pub id: i64,
    pub name: String,
    /// `http(s)://host[:port]`, without a trailing slash.
    pub url: String,
    pub username: String,
    /// Names the keychain entry holding the sign-in token; never sent to
    /// the UI.
    #[serde(skip)]
    pub credential_ref: String,
    pub created_at: i64,
    /// Largest picture height to stream (the server transcodes down to
    /// it); `None` plays the original file.
    pub stream_max_height: Option<i64>,
}

const COLUMNS: &str = "id, name, url, username, credential_ref, created_at, stream_max_height";

impl Database {
    pub async fn add_remote_server(
        &self,
        name: &str,
        url: &str,
        username: &str,
        credential_ref: &str,
    ) -> DbResult<RemoteServer> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("a server needs a name".into()));
        }
        let taken: Option<i64> = sqlx::query_scalar("SELECT id FROM remote_servers WHERE url = ?")
            .bind(url)
            .fetch_optional(&self.pool)
            .await?;
        if taken.is_some() {
            return Err(DbError::Invalid(format!("{url} is already added")));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO remote_servers (name, url, username, credential_ref, created_at)
             VALUES (?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(name)
        .bind(url)
        .bind(username)
        .bind(credential_ref)
        .bind(now())
        .fetch_one(&self.pool)
        .await?;
        self.get_remote_server(id).await
    }

    pub async fn list_remote_servers(&self) -> DbResult<Vec<RemoteServer>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM remote_servers ORDER BY name COLLATE NOCASE, id"
        )))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_remote_server(&self, id: i64) -> DbResult<RemoteServer> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM remote_servers WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("server", id))
    }

    /// Stream at most `max_height` lines from this server (144 to 4320),
    /// or the original file with `None`.
    pub async fn set_remote_stream_quality(
        &self,
        id: i64,
        max_height: Option<i64>,
    ) -> DbResult<RemoteServer> {
        if max_height.is_some_and(|h| !(144..=4320).contains(&h)) {
            return Err(DbError::Invalid(
                "the streaming height is from 144 to 4320".into(),
            ));
        }
        let done = sqlx::query("UPDATE remote_servers SET stream_max_height = ? WHERE id = ?")
            .bind(max_height)
            .bind(id)
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::not_found("server", id));
        }
        self.get_remote_server(id).await
    }

    /// Replace the keychain reference after signing in again.
    pub async fn set_remote_server_credential(
        &self,
        id: i64,
        credential_ref: &str,
    ) -> DbResult<()> {
        sqlx::query("UPDATE remote_servers SET credential_ref = ? WHERE id = ?")
            .bind(credential_ref)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn remove_remote_server(&self, id: i64) -> DbResult<()> {
        let r = sqlx::query("DELETE FROM remote_servers WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(DbError::not_found("server", id));
        }
        Ok(())
    }
}
