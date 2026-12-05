//! Saved network locations (`network_sources`). Passwords are not stored
//! here: `credential_ref` names an entry in the OS keychain.

use serde::Serialize;

use crate::{Database, DbError, DbResult, now};

const KINDS: [&str; 6] = ["smb", "nfs", "http", "ftp", "webdav", "dlna"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSource {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub uri: String,
    pub username: Option<String>,
    /// The keychain entry holding the password; never sent to the UI.
    #[serde(skip)]
    pub credential_ref: Option<String>,
    pub created_at: i64,
}

const COLUMNS: &str = "id, name, kind, uri, username, credential_ref, created_at";

impl Database {
    pub async fn add_network_source(
        &self,
        name: &str,
        kind: &str,
        uri: &str,
        username: Option<&str>,
        credential_ref: Option<&str>,
    ) -> DbResult<NetworkSource> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("a network location needs a name".into()));
        }
        if !KINDS.contains(&kind) {
            return Err(DbError::Invalid(format!("unknown network kind {kind}")));
        }
        let mut tx = self.write_tx().await?;
        let source: NetworkSource = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "INSERT INTO network_sources (name, kind, uri, username, credential_ref, created_at)
             VALUES (?, ?, ?, ?, ?, ?) RETURNING {COLUMNS}"
        )))
        .bind(name)
        .bind(kind)
        .bind(uri)
        .bind(username.filter(|u| !u.is_empty()))
        .bind(credential_ref)
        .bind(now())
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(source)
    }

    pub async fn list_network_sources(&self) -> DbResult<Vec<NetworkSource>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM network_sources ORDER BY name COLLATE NOCASE, id"
        )))
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn get_network_source(&self, id: i64) -> DbResult<NetworkSource> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM network_sources WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(self.pool())
        .await?
        .ok_or_else(|| DbError::not_found("network source", id))
    }

    pub async fn rename_network_source(&self, id: i64, name: &str) -> DbResult<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("a network location needs a name".into()));
        }
        let mut tx = self.write_tx().await?;
        let n = sqlx::query("UPDATE network_sources SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        if n == 0 {
            return Err(DbError::not_found("network source", id));
        }
        Ok(())
    }

    /// Delete a source and return it, so its keychain entry can be removed.
    pub async fn remove_network_source(&self, id: i64) -> DbResult<NetworkSource> {
        let mut tx = self.write_tx().await?;
        let source: NetworkSource = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "DELETE FROM network_sources WHERE id = ? RETURNING {COLUMNS}"
        )))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| DbError::not_found("network source", id))?;
        tx.commit().await?;
        Ok(source)
    }
}
