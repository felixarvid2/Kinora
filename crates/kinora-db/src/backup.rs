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
        let checked = async {
            let ok: String = sqlx::query_scalar("PRAGMA integrity_check")
                .fetch_one(&mut conn)
                .await?;
            if ok != "ok" {
                return Err(DbError::Invalid(format!(
                    "backup failed the integrity check: {ok}"
                )));
            }
            sqlx::query_scalar::<_, Option<i64>>(
                "SELECT MAX(version) FROM _sqlx_migrations WHERE success = 1",
            )
            .fetch_one(&mut conn)
            .await
            .map_err(|_| DbError::Invalid("not a Kinora database".into()))
        }
        .await;
        // Close the file on every path, before the caller renames or removes it: a connection
        // that is only dropped is closed later on a background thread, and on Windows an open
        // file cannot be renamed (a damaged staged restore would then never be set aside).
        let closed = conn.close().await;
        let version = checked?;
        closed?;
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

/// The file a restore waits in until the next start, beside the database.
pub fn pending_restore_path(db_path: &Path) -> std::path::PathBuf {
    let mut name = db_path.as_os_str().to_owned();
    name.push(".restore");
    std::path::PathBuf::from(name)
}

/// The database's companion files that move with it.
fn with_suffix(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    std::path::PathBuf::from(name)
}

impl Database {
    /// Check `backup` and copy it beside the database at `db_path`, to
    /// replace it at the next start ([`Database::apply_pending_restore`]).
    /// The running database is not touched. Returns the backup's schema.
    pub async fn stage_restore(backup: &Path, db_path: &Path) -> DbResult<i64> {
        Database::verify_backup(backup).await?;
        let staged = pending_restore_path(db_path);
        let partial = with_suffix(&staged, ".part");
        tokio::fs::copy(backup, &partial)
            .await
            .map_err(|e| DbError::Invalid(format!("cannot copy the backup: {e}")))?;
        // Check the copy, not only the original.
        let version = match Database::verify_backup(&partial).await {
            Ok(v) => v,
            Err(e) => {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(e);
            }
        };
        tokio::fs::rename(&partial, &staged)
            .await
            .map_err(|e| DbError::Invalid(format!("cannot stage the backup: {e}")))?;
        Ok(version)
    }

    /// Cancel a restore staged with [`Database::stage_restore`].
    pub async fn cancel_restore(db_path: &Path) -> DbResult<bool> {
        match tokio::fs::remove_file(pending_restore_path(db_path)).await {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(DbError::Invalid(format!("cannot cancel the restore: {e}"))),
        }
    }

    /// Run before the database is opened. If a restore is staged and still
    /// passes the checks, the current database (with its WAL files) is
    /// moved to `keep_dir` as `library-before-restore-<stamp>.db` and the
    /// backup takes its place. A staged file that fails the checks is
    /// renamed `.restore.failed` and the current database is kept.
    /// Returns where the previous database was kept, when a restore ran.
    pub async fn apply_pending_restore(
        db_path: &Path,
        keep_dir: &Path,
    ) -> DbResult<Option<std::path::PathBuf>> {
        let staged = pending_restore_path(db_path);
        if !staged.exists() {
            return Ok(None);
        }
        if let Err(e) = Database::verify_backup(&staged).await {
            let _ = tokio::fs::rename(&staged, with_suffix(&staged, ".failed")).await;
            return Err(e);
        }
        let io = |e: std::io::Error| DbError::Invalid(format!("cannot restore the backup: {e}"));
        tokio::fs::create_dir_all(keep_dir).await.map_err(io)?;
        let stamp = crate::now();
        let kept = keep_dir.join(format!("library-before-restore-{stamp}.db"));
        if db_path.exists() {
            tokio::fs::rename(db_path, &kept).await.map_err(io)?;
            for suffix in ["-wal", "-shm"] {
                let companion = with_suffix(db_path, suffix);
                if companion.exists() {
                    tokio::fs::rename(&companion, with_suffix(&kept, suffix))
                        .await
                        .map_err(io)?;
                }
            }
        }
        tokio::fs::rename(&staged, db_path).await.map_err(io)?;
        Ok(Some(kept))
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

    #[tokio::test]
    async fn rollback_populated_v1_library_and_recover_later_changes() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("library.db");
        let backup = dir.path().join("v1.db");
        let db = Database::open(&live).await.unwrap();
        // 1.0.0 ships migrations 1 through 21. Keep the fixture on that
        // schema when adding a future migration.
        assert_eq!(db.schema_version().await.unwrap(), 21);
        db.create_library("Films", kinora_core::LibraryKind::Movies)
            .await
            .unwrap();
        let key = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
        let episode = format!("{key}/1/2");
        db.set_stream_title(
            &crate::StreamTitle {
                location: key.into(),
                title: "Series".into(),
                year: None,
                poster: None,
            },
            true,
        )
        .await
        .unwrap();
        let point = crate::PositionUpdate {
            location: &episode,
            file_id: None,
            position_ms: 1740000,
            duration_ms: Some(3600000),
            audio_track: Some(1),
            subtitle_track: Some(3),
            subtitle_delay_ms: 120,
            audio_delay_ms: 0,
        };
        db.save_checkpoint(&point, None, Some("sv")).await.unwrap();
        db.start_history(&episode, Some("Episode 2")).await.unwrap();
        let mut settings = db.load_settings().await.unwrap();
        settings.subtitles.languages = vec!["sv".into()];
        db.save_settings(&settings).await.unwrap();
        db.backup_to(&backup).await.unwrap();
        db.clear_position(&episode).await.unwrap();
        db.save_settings(&Default::default()).await.unwrap();
        db.close().await;
        Database::stage_restore(&backup, &live).await.unwrap();
        let kept = Database::apply_pending_restore(&live, &dir.path().join("keep"))
            .await
            .unwrap()
            .unwrap();
        let restored = Database::open(&live).await.unwrap();
        let (position, _, choice) = restored.resume_checkpoint(&episode).await.unwrap().unwrap();
        assert_eq!(
            (position.position_ms, position.subtitle_delay_ms),
            (1740000, 120)
        );
        assert_eq!(choice.as_deref(), Some("sv"));
        assert_eq!(restored.load_settings().await.unwrap(), settings);
        assert_eq!(restored.list_libraries().await.unwrap().len(), 1);
        assert_eq!(restored.stream_titles(None).await.unwrap().len(), 1);
        assert_eq!(restored.all_history().await.unwrap().len(), 1);
        let later = Database::open(&kept).await.unwrap();
        assert!(later.get_position(&episode).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_staged_restore_replaces_the_database_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("library.db");
        let keep = dir.path().join("backups");
        let db = Database::open(&live).await.unwrap();
        db.create_library("Films", kinora_core::LibraryKind::Movies)
            .await
            .unwrap();
        let backup = dir.path().join("backup.db");
        db.backup_to(&backup).await.unwrap();
        db.create_library("Music", kinora_core::LibraryKind::Music)
            .await
            .unwrap();

        // Junk is refused before anything is staged.
        let junk = dir.path().join("junk.db");
        std::fs::write(&junk, b"not a database").unwrap();
        assert!(Database::stage_restore(&junk, &live).await.is_err());
        assert!(!pending_restore_path(&live).exists());

        Database::stage_restore(&backup, &live).await.unwrap();
        // The running database is untouched until the next start.
        assert_eq!(db.list_libraries().await.unwrap().len(), 2);
        db.close().await;

        let kept = Database::apply_pending_restore(&live, &keep)
            .await
            .unwrap()
            .expect("a restore ran");
        let restored = Database::open(&live).await.unwrap();
        assert_eq!(restored.list_libraries().await.unwrap().len(), 1);
        restored.close().await;
        // The previous database is kept, whole.
        let before = Database::open(&kept).await.unwrap();
        assert_eq!(before.list_libraries().await.unwrap().len(), 2);
        before.close().await;
        assert!(
            Database::apply_pending_restore(&live, &keep)
                .await
                .unwrap()
                .is_none()
        );

        // Cancelling removes the staged copy.
        Database::stage_restore(&backup, &live).await.unwrap();
        assert!(Database::cancel_restore(&live).await.unwrap());
        assert!(!pending_restore_path(&live).exists());

        // A staged file damaged meanwhile is set aside and the database kept.
        std::fs::write(pending_restore_path(&live), b"damaged").unwrap();
        assert!(Database::apply_pending_restore(&live, &keep).await.is_err());
        assert!(dir.path().join("library.db.restore.failed").exists());
        let still = Database::open(&live).await.unwrap();
        assert_eq!(still.list_libraries().await.unwrap().len(), 1);
    }
}
