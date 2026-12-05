use std::path::Path;

use crate::{Database, DbError, DbResult};

impl Database {
    /// Write a consistent copy of the database to `dest` (which must not exist)
    /// using SQLite's `VACUUM INTO`. Safe while the app is running.
    pub async fn backup_to(&self, dest: &Path) -> DbResult<()> {
        if dest.exists() {
            return Err(DbError::Invalid(format!(
                "{} already exists",
                dest.display()
            )));
        }
        let dest = dest
            .to_str()
            .ok_or_else(|| DbError::Invalid("backup path is not valid UTF-8".into()))?;
        sqlx::query("VACUUM INTO ?")
            .bind(dest)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Check that a file is a Kinora database this version can open. Used
    /// before restoring a backup over the live database.
    pub async fn verify_backup(path: &Path) -> DbResult<i64> {
        use sqlx::sqlite::SqliteConnectOptions;
        use sqlx::{ConnectOptions, Connection};
        let mut conn = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .connect()
            .await?;
        let ok: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&mut conn)
            .await?;
        if ok != "ok" {
            return Err(DbError::Invalid(format!(
                "backup failed the integrity check: {ok}"
            )));
        }
        let version: Option<i64> =
            sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations WHERE success = 1")
                .fetch_one(&mut conn)
                .await
                .map_err(|_| DbError::Invalid("not a Kinora database".into()))?;
        conn.close().await?;
        let version = version.ok_or_else(|| DbError::Invalid("not a Kinora database".into()))?;
        let supported = crate::MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0);
        if version > supported {
            return Err(DbError::Invalid(format!(
                "backup is from a newer Kinora (schema {version}, this version supports {supported})"
            )));
        }
        Ok(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn backup_and_verify() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("lib.db")).await.unwrap();
        db.create_library("Films", kinora_core::LibraryKind::Movies)
            .await
            .unwrap();
        let dest = dir.path().join("backup.db");
        db.backup_to(&dest).await.unwrap();
        assert_eq!(
            Database::verify_backup(&dest).await.unwrap(),
            crate::tests::latest_schema()
        );
        let restored = Database::open(&dest).await.unwrap();
        assert_eq!(restored.list_libraries().await.unwrap().len(), 1);
        assert!(db.backup_to(&dest).await.is_err(), "refuses to overwrite");
    }
}
