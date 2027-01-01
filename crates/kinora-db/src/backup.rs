use std::path::Path;

use crate::{Database, DbError, DbResult};

impl Database {
    /// Server restores must never make a signed-out device valid again.
    /// Operate on a fresh private snapshot before publishing it.
    pub async fn backup_server_to(&self, dest: &Path) -> DbResult<()> {
        use sqlx::{ConnectOptions, Connection, sqlite::SqliteConnectOptions};
        self.backup_to(dest).await?;
        let mut copy = SqliteConnectOptions::new().filename(dest).connect().await?;
        let deleted = sqlx::query("DELETE FROM sessions").execute(&mut copy).await;
        copy.close().await?;
        deleted?;
        Self::verify_backup(dest).await?;
        Ok(())
    }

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
    async fn upgrade_and_restore_a_v193_stream_library() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let live = dir.path().join("library.db");
        let backup = dir.path().join("v193.db");
        let subtitle = dir.path().join("Svenska åäö.srt");
        std::fs::write(&subtitle, "1\n00:29:00,000 --> 00:29:03,000\nHej!\n")?;
        let path = subtitle.to_str().unwrap();
        let series = "kinora-stream://v1/demo/series/42";
        let first = format!("{series}/1/1");
        let second = format!("{series}/1/2");
        // Pin both the schema and the on-disk representations from v1.9.3.
        let pool = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&live)
                .create_if_missing(true),
        )
        .await?;
        crate::MIGRATOR.run_to(21, &pool).await?;
        sqlx::query("INSERT INTO saved_stream_titles (user_id, location, title, saved_at) VALUES (1, ?, 'Show', 1)")
            .bind(series).execute(&pool).await?;
        sqlx::query("INSERT INTO watch_history (user_id, location, started_at, ended_at, completed) VALUES (1, ?, 1, 2, 1)")
            .bind(&first).execute(&pool).await?;
        let choice = serde_json::json!({"language":"sv","title":null,"forced":false,"external":true,"file":path}).to_string();
        sqlx::query("INSERT INTO playback_positions
            (user_id, location, position_ms, duration_ms, audio_track, subtitle_track, audio_delay_ms,
             subtitle_delay_ms, stream_replay, subtitle_choice, updated_at)
            VALUES (1, ?, 1740000, 3600000, 2, 3, 125, -250, ?, ?, 3)")
            .bind(&second)
            .bind(r#"{"kind":"debrid","id":"ABC","fileId":7,"filename":"S01E02.mkv"}"#)
            .bind(&choice).execute(&pool).await?;
        sqlx::query(
            "INSERT INTO stream_subtitles (user_id, location, path, added_at) VALUES (1, ?, ?, 3)",
        )
        .bind(&second)
        .bind(path)
        .execute(&pool)
        .await?;
        pool.close().await;
        std::fs::copy(&live, &backup)?;
        assert_eq!(Database::verify_backup(&backup).await?, 21);

        for restore in [false, true] {
            if restore {
                Database::stage_restore(&backup, &live).await?;
                let kept = Database::apply_pending_restore(&live, &dir.path().join("keep"))
                    .await?
                    .unwrap();
                let previous = Database::open(&kept).await?;
                assert!(previous.get_position(&second).await?.is_none());
                previous.close().await;
            }
            let db = Database::open(&live).await?;
            assert_eq!(db.stream_titles(Some(series)).await?[0].title, "Show");
            let progress = db.stream_progress(series).await?;
            assert!(progress.iter().any(|e| e.location == first && e.watched));
            assert!(
                progress
                    .iter()
                    .any(|e| e.location == second && !e.watched && e.position_ms == 1_740_000)
            );
            let (pos, source, saved) = db.resume_checkpoint(&second).await?.unwrap();
            assert_eq!((pos.audio_track, pos.subtitle_track), (Some(2), Some(3)));
            assert_eq!((pos.audio_delay_ms, pos.subtitle_delay_ms), (125, -250));
            assert_eq!(
                source,
                Some(crate::StreamReplay::Debrid {
                    id: "ABC".into(),
                    file_id: 7,
                    filename: "S01E02.mkv".into()
                })
            );
            assert_eq!(saved.as_ref(), Some(&choice));
            let paths = db.downloaded_subtitles(&second).await?;
            assert_eq!(paths, [path]);
            assert!(std::fs::read_to_string(&paths[0])?.contains("Hej!"));
            if !restore {
                db.clear_position(&second).await?;
            }
            db.close().await;
        }
        Ok(())
    }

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
        // Create the backup with the original 1.0 schema, then let
        // Database::open migrate the restored library.
        let pool = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&live)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        crate::MIGRATOR.run_to(21, &pool).await.unwrap();
        let db = Database {
            pool,
            user_id: crate::LOCAL_USER_ID,
            cache_bytes: Default::default(),
        };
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
        // Seed the historical schema without relying on today's checkpoint columns.
        sqlx::query("INSERT INTO playback_positions(user_id,location,position_ms,duration_ms,audio_track,subtitle_track,subtitle_delay_ms,audio_delay_ms,subtitle_choice,updated_at)
            VALUES (?, ?, 1740000, 3600000, 1, 3, 120, 0, 'sv', ?)")
            .bind(db.user_id).bind(&episode).bind(crate::now()).execute(&db.pool).await.unwrap();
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
