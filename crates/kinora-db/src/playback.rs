use crate::{Database, DbResult, HistoryEntry, PlaybackPosition, now};

const POSITION_COLUMNS: &str = "location, file_id, position_ms, duration_ms, audio_track, subtitle_track, \
                                subtitle_delay_ms, audio_delay_ms, updated_at";

/// Durable identities only. Session servers and unrestricted URLs expire.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum StreamReplay {
    Torrent {
        hash: String,
        filename: String,
    },
    Debrid {
        id: String,
        file_id: usize,
        filename: String,
    },
    Stremio {
        addon: String,
        video: String,
        key: String,
        filename: String,
        cached: bool,
    },
    Direct {
        url: String,
    },
}

impl StreamReplay {
    pub fn valid(&self) -> bool {
        match self {
            Self::Torrent { hash, filename } => {
                hash.len() == 40
                    && hash.bytes().all(|c| c.is_ascii_hexdigit())
                    && !filename.is_empty()
            }
            Self::Debrid { id, .. } => {
                !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric())
            }
            Self::Stremio {
                addon,
                video,
                key,
                filename,
                ..
            } => {
                addon.len() == 32
                    && key.len() == 64
                    && addon
                        .bytes()
                        .chain(key.bytes())
                        .all(|b| b.is_ascii_hexdigit())
                    && video.starts_with("tt")
                    && video.len() <= 24
                    && video[2..].bytes().all(|b| b.is_ascii_digit() || b == b':')
                    && filename.len() <= 2048
                    && !filename.contains("://")
            }
            Self::Direct { url } => url.starts_with("https://") && !url.contains(['?', '#', '@']),
        }
    }
}

/// Data written when playback stops or periodically during playback.
#[derive(Debug, Clone, Default)]
pub struct PositionUpdate<'a> {
    pub location: &'a str,
    pub file_id: Option<i64>,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub subtitle_delay_ms: i64,
    pub audio_delay_ms: i64,
}

impl Database {
    /// Remember a downloaded subtitle file for `location`, so it is loaded
    /// whenever that plays.
    pub async fn remember_subtitle(&self, location: &str, path: &str) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO downloaded_subtitles (location, path, added_at) VALUES (?, ?, ?)
             ON CONFLICT(location, path) DO UPDATE SET added_at = excluded.added_at",
        )
        .bind(location)
        .bind(path)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A manually selected subtitle belongs only to the current profile.
    pub async fn remember_stream_subtitle(&self, location: &str, path: &str) -> DbResult<()> {
        sqlx::query(
            "INSERT OR IGNORE INTO stream_subtitles (user_id, location, path, added_at) VALUES (?, ?, ?, ?)",
        )
        .bind(self.user_id)
        .bind(location)
        .bind(path)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Downloaded and manually selected files for `location`, oldest first (the order
    /// they were loaded in, so remembered track numbers still match).
    pub async fn downloaded_subtitles(&self, location: &str) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT path FROM (
                SELECT path, added_at FROM downloaded_subtitles WHERE location = ?1
                UNION ALL
                SELECT path, added_at FROM stream_subtitles WHERE location = ?1 AND user_id = ?2
             ) GROUP BY path ORDER BY MIN(added_at), path",
        )
        .bind(location)
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn stream_replay(&self, location: &str) -> DbResult<Option<StreamReplay>> {
        let data: Option<String> = sqlx::query_scalar(
            "SELECT stream_replay FROM playback_positions WHERE user_id = ? AND location = ? AND stream_replay IS NOT NULL",
        ).bind(self.user_id).bind(location).fetch_optional(&self.pool).await?;
        Ok(data
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .filter(StreamReplay::valid))
    }

    pub async fn save_position(&self, u: &PositionUpdate<'_>) -> DbResult<()> {
        self.save_position_with_source(u, None).await
    }

    pub async fn save_position_with_source(
        &self,
        u: &PositionUpdate<'_>,
        source: Option<&StreamReplay>,
    ) -> DbResult<()> {
        self.save_checkpoint(u, source, None).await
    }

    /// Keep a stream's track identity, source and position in a single write.
    pub async fn save_checkpoint(
        &self,
        u: &PositionUpdate<'_>,
        source: Option<&StreamReplay>,
        subtitle_choice: Option<&str>,
    ) -> DbResult<()> {
        self.save_checkpoint_with_layout(u, source, subtitle_choice, None)
            .await
    }

    pub async fn save_checkpoint_with_layout(
        &self,
        u: &PositionUpdate<'_>,
        source: Option<&StreamReplay>,
        subtitle_choice: Option<&str>,
        layout: Option<&str>,
    ) -> DbResult<()> {
        let replay = source
            .filter(|s| u.location.starts_with("kinora-stream://v1/") && s.valid())
            .map(serde_json::to_string)
            .transpose()?;
        sqlx::query(
            "INSERT INTO playback_positions (user_id, location, file_id, position_ms, duration_ms, audio_track,
                 subtitle_track, subtitle_delay_ms, audio_delay_ms, updated_at, stream_replay, subtitle_choice, resume_layout)
             VALUES (?1, ?2, COALESCE(?3, (SELECT id FROM media_files WHERE path = ?2)), ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(user_id, location) DO UPDATE SET
                 file_id = excluded.file_id, position_ms = excluded.position_ms, duration_ms = excluded.duration_ms,
                 audio_track = excluded.audio_track, subtitle_track = excluded.subtitle_track,
                 subtitle_delay_ms = excluded.subtitle_delay_ms, audio_delay_ms = excluded.audio_delay_ms,
                 updated_at = excluded.updated_at, stream_replay = excluded.stream_replay,
                 subtitle_choice = excluded.subtitle_choice, resume_layout = excluded.resume_layout",
        )
        .bind(self.user_id)
        .bind(u.location)
        .bind(u.file_id)
        .bind(u.position_ms.max(0))
        .bind(u.duration_ms)
        .bind(u.audio_track)
        .bind(u.subtitle_track)
        .bind(u.subtitle_delay_ms)
        .bind(u.audio_delay_ms)
        .bind(now())
        .bind(replay)
        .bind(subtitle_choice)
        .bind(layout)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// One consistent read, with private track/source data kept out of UI responses.
    pub async fn resume_checkpoint(
        &self,
        location: &str,
    ) -> DbResult<Option<(PlaybackPosition, Option<StreamReplay>, Option<String>)>> {
        Ok(self
            .resume_with_layout(location)
            .await?
            .map(|(p, s, c, _)| (p, s, c)))
    }

    pub async fn resume_with_layout(
        &self,
        location: &str,
    ) -> DbResult<
        Option<(
            PlaybackPosition,
            Option<StreamReplay>,
            Option<String>,
            Option<String>,
        )>,
    > {
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            position: PlaybackPosition,
            resume_layout: Option<String>,
            stream_replay: Option<String>,
            subtitle_choice: Option<String>,
        }
        let row: Option<Row> =
            sqlx::query_as("SELECT * FROM playback_positions WHERE user_id = ? AND location = ?")
                .bind(self.user_id)
                .bind(location)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|row| {
            let source = row
                .stream_replay
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .filter(StreamReplay::valid);
            (row.position, source, row.subtitle_choice, row.resume_layout)
        }))
    }

    pub async fn get_position(&self, location: &str) -> DbResult<Option<PlaybackPosition>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {POSITION_COLUMNS} FROM playback_positions WHERE user_id = ? AND location = ?"
        )))
        .bind(self.user_id)
        .bind(location)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Upgrade an older stream URL after the viewer identifies the title.
    /// Track numbers belong to the old file. An existing catalogue bookmark wins.
    pub async fn adopt_stream_position(&self, old: &str, location: &str) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query(
            "UPDATE OR IGNORE playback_positions SET location = ?, audio_track = NULL, subtitle_track = NULL, subtitle_choice = NULL
             WHERE user_id = ? AND location = ? AND file_id IS NULL",
        )
        .bind(location)
        .bind(self.user_id)
        .bind(old)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE watch_history SET location = ? WHERE user_id = ? AND location = ? AND file_id IS NULL",
        )
        .bind(location)
        .bind(self.user_id)
        .bind(old)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT OR IGNORE INTO downloaded_subtitles (location, path, added_at)
            SELECT ?, path, added_at FROM downloaded_subtitles WHERE location = ?",
        )
        .bind(location)
        .bind(old)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Forget the resume point (after the file was watched to the end).
    pub async fn clear_position(&self, location: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM playback_positions WHERE user_id = ? AND location = ?")
            .bind(self.user_id)
            .bind(location)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Partially watched locations, most recent first ("Continue watching").
    pub async fn in_progress(&self, limit: i64) -> DbResult<Vec<PlaybackPosition>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {POSITION_COLUMNS} FROM playback_positions WHERE user_id = ? AND position_ms > 0
             ORDER BY updated_at DESC LIMIT ?"
        )))
        .bind(self.user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Record that playback of `location` started; returns the history id.
    pub async fn start_history(&self, location: &str, title: Option<&str>) -> DbResult<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO watch_history (user_id, location, title, file_id, item_id, started_at)
             VALUES (?1, ?2, ?3, (SELECT id FROM media_files WHERE path = ?2),
                     (SELECT item_id FROM media_item_files mif JOIN media_files f ON f.id = mif.file_id
                      WHERE f.path = ?2 LIMIT 1), ?4)
             RETURNING id",
        )
        .bind(self.user_id)
        .bind(location)
        .bind(title)
        .bind(now())
        .fetch_one(&self.pool)
        .await?)
    }

    /// Close a history entry. When `completed`, library items played from this
    /// file are marked watched and their play count increases.
    pub async fn finish_history(
        &self,
        id: i64,
        position_ms: i64,
        duration_ms: Option<i64>,
        completed: bool,
        title: Option<&str>,
    ) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        let ts = now();
        // A retried end event must not count a single viewing twice or
        // close another profile's session.
        let closed = sqlx::query(
            "UPDATE watch_history SET ended_at = ?1, position_ms = ?2, duration_ms = ?3, completed = ?4,
                 title = COALESCE(?5, title) WHERE id = ?6 AND user_id = ?7 AND ended_at IS NULL",
        )
            .bind(ts)
            .bind(position_ms)
            .bind(duration_ms)
            .bind(completed)
            .bind(title)
            .bind(id)
            .bind(self.user_id)
            .execute(&mut *tx)
            .await?;
        if closed.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(());
        }
        if completed {
            sqlx::query(
                "INSERT INTO user_item_data (user_id, item_id, watched, play_count, last_played_at)
                 SELECT h.user_id, mif.item_id, 1, 1, ?
                 FROM watch_history h JOIN media_item_files mif ON mif.file_id = h.file_id WHERE h.id = ?
                 ON CONFLICT(user_id, item_id) DO UPDATE SET
                     watched = 1, play_count = play_count + 1, last_played_at = excluded.last_played_at",
            )
            .bind(ts)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "INSERT INTO user_item_data (user_id, item_id, last_played_at)
                 SELECT h.user_id, mif.item_id, ?
                 FROM watch_history h JOIN media_item_files mif ON mif.file_id = h.file_id WHERE h.id = ?
                 ON CONFLICT(user_id, item_id) DO UPDATE SET last_played_at = excluded.last_played_at",
            )
            .bind(ts)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Most recent playback sessions, newest first.
    /// The whole watch history, oldest first, for exporting.
    pub async fn all_history(&self) -> DbResult<Vec<HistoryEntry>> {
        Ok(sqlx::query_as(
            "SELECT id, location, title, file_id, item_id, started_at, ended_at, position_ms, duration_ms, completed
             FROM watch_history WHERE user_id = ? ORDER BY started_at, id",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn recent_history(&self, limit: i64) -> DbResult<Vec<HistoryEntry>> {
        Ok(sqlx::query_as(
            "SELECT id, location, title, file_id, item_id, started_at, ended_at, position_ms, duration_ms, completed
             FROM watch_history WHERE user_id = ? ORDER BY started_at DESC, id DESC LIMIT ?",
        )
        .bind(self.user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrading_existing_stream_positions_keeps_the_file_track_and_delay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let old = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        crate::MIGRATOR.run_to(20, &old).await.unwrap();
        let key = "kinora-stream://v1/demo/series/42/1/1";
        let source = StreamReplay::Torrent {
            hash: "a".repeat(40),
            filename: "episode.mkv".into(),
        };
        sqlx::query(
            "INSERT INTO playback_positions
             (user_id, location, position_ms, subtitle_track, subtitle_delay_ms, stream_replay, updated_at)
             VALUES (?, ?, 1740000, 3, -250, ?, 1)",
        )
        .bind(crate::LOCAL_USER_ID)
        .bind(key)
        .bind(serde_json::to_string(&source).unwrap())
        .execute(&old)
        .await
        .unwrap();
        old.close().await;

        let db = Database::open(&path).await.unwrap();
        let (position, replay, choice) = db.resume_checkpoint(key).await.unwrap().unwrap();
        assert_eq!(position.position_ms, 1_740_000);
        assert_eq!(position.subtitle_track, Some(3));
        assert_eq!(position.subtitle_delay_ms, -250);
        assert_eq!(replay, Some(source));
        assert!(choice.is_none());
    }

    #[tokio::test]
    async fn subtitle_metadata_follows_only_its_episode_and_user() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let db = Database::open(&path).await.unwrap();
        let location = "kinora-stream://v1/provider/series/title/2/1";
        let point = PositionUpdate {
            location,
            position_ms: 1_740_000,
            subtitle_track: Some(2),
            ..Default::default()
        };
        let choice = r#"{"language":"sv","title":"SDH"}"#;
        db.save_checkpoint(&point, None, Some(choice))
            .await
            .unwrap();
        db.remember_stream_subtitle(location, "/private/sv.srt")
            .await
            .unwrap();
        let other = db.for_user(42);
        assert!(
            other
                .downloaded_subtitles(location)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(other.resume_checkpoint(location).await.unwrap().is_none());
        assert!(
            db.resume_checkpoint("kinora-stream://v1/provider/series/title/2/2")
                .await
                .unwrap()
                .is_none()
        );
        drop(other);
        drop(db);
        let db = Database::open(&path).await.unwrap();
        let (p, _, metadata) = db.resume_checkpoint(location).await.unwrap().unwrap();
        assert_eq!(p.position_ms, 1_740_000);
        assert_eq!(p.subtitle_track, Some(2));
        assert_eq!(
            db.downloaded_subtitles(location).await.unwrap(),
            ["/private/sv.srt"]
        );
        assert_eq!(metadata.as_deref(), Some(choice));
        db.save_checkpoint(
            &PositionUpdate {
                subtitle_track: Some(-1),
                ..point
            },
            None,
            None,
        )
        .await
        .unwrap();
        assert!(
            db.resume_checkpoint(location)
                .await
                .unwrap()
                .unwrap()
                .2
                .is_none()
        );
        db.clear_position(location).await.unwrap();
        assert!(db.resume_checkpoint(location).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn stream_source_and_position_survive_restart_as_one_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let db = Database::open(&path).await.unwrap();
        let key = "kinora-stream://v1/provider/series/title/2/1";
        let point = PositionUpdate {
            location: key,
            position_ms: 1_740_000,
            ..Default::default()
        };
        let torrent = StreamReplay::Torrent {
            hash: "b".repeat(40),
            filename: "folder/S02E01.mkv".into(),
        };
        db.save_position_with_source(&point, Some(&torrent))
            .await
            .unwrap();
        drop(db);
        let db = Database::open(&path).await.unwrap();
        assert_eq!(
            db.get_position(key).await.unwrap().unwrap().position_ms,
            1_740_000
        );
        assert_eq!(db.stream_replay(key).await.unwrap(), Some(torrent));
        let other = db.for_user(db.create_user("test", "hash", false).await.unwrap().id);
        assert_eq!(other.stream_replay(key).await.unwrap(), None);
        let rd = StreamReplay::Debrid {
            id: "AB1".into(),
            file_id: 42,
            filename: "episode.mkv".into(),
        };
        db.save_position_with_source(&point, Some(&rd))
            .await
            .unwrap();
        assert_eq!(db.stream_replay(key).await.unwrap(), Some(rd));
        let addon = StreamReplay::Stremio {
            addon: "a".repeat(32),
            video: "tt1234567:1:2".into(),
            key: "b".repeat(64),
            filename: "Show.mkv".into(),
            cached: true,
        };
        db.save_position_with_source(&point, Some(&addon))
            .await
            .unwrap();
        assert_eq!(db.stream_replay(key).await.unwrap(), Some(addon));
        db.clear_position(key).await.unwrap();
        assert_eq!(db.stream_replay(key).await.unwrap(), None);
        for url in [
            "http://127.0.0.1/t/secret",
            "https://example.org/a?token=private",
        ] {
            db.save_position_with_source(&point, Some(&StreamReplay::Direct { url: url.into() }))
                .await
                .unwrap();
            assert!(db.stream_replay(key).await.unwrap().is_none());
        }
    }

    #[tokio::test]
    async fn stream_bookmark_survives_a_source_change() {
        let db = Database::open_in_memory().await.unwrap();
        let old = "http://127.0.0.1:1234/t/token/1/0/movie.mkv";
        let key = "kinora-stream://v1/provider/series/title/2/1";
        db.save_position(&PositionUpdate {
            location: old,
            position_ms: 1_740_000,
            subtitle_track: Some(4),
            ..Default::default()
        })
        .await
        .unwrap();
        db.start_history(old, Some("Show")).await.unwrap();
        db.remember_subtitle(old, "movie.sv.srt").await.unwrap();
        db.adopt_stream_position(old, key).await.unwrap();
        let saved = db.get_position(key).await.unwrap().unwrap();
        assert_eq!(saved.position_ms, 1_740_000);
        assert!(saved.subtitle_track.is_none());
        assert!(db.get_position(old).await.unwrap().is_none());
        assert_eq!(db.recent_history(1).await.unwrap()[0].location, key);
        assert_eq!(
            db.downloaded_subtitles(key).await.unwrap(),
            ["movie.sv.srt"]
        );
        db.save_position(&PositionUpdate {
            location: old,
            position_ms: 10_000,
            ..Default::default()
        })
        .await
        .unwrap();
        db.adopt_stream_position(old, key).await.unwrap();
        assert_eq!(
            db.get_position(key).await.unwrap().unwrap().position_ms,
            1_740_000
        );
    }

    #[tokio::test]
    async fn positions_upsert_and_clear() {
        let db = Database::open_in_memory().await.unwrap();
        let loc = "/videos/a.mkv";
        assert!(db.get_position(loc).await.unwrap().is_none());
        let mut u = PositionUpdate {
            location: loc,
            position_ms: 1000,
            duration_ms: Some(60_000),
            ..Default::default()
        };
        db.save_position(&u).await.unwrap();
        u.position_ms = 5000;
        u.subtitle_track = Some(2);
        db.save_position(&u).await.unwrap();
        let p = db.get_position(loc).await.unwrap().unwrap();
        assert_eq!((p.position_ms, p.subtitle_track), (5000, Some(2)));
        assert_eq!(db.in_progress(10).await.unwrap().len(), 1);
        db.clear_position(loc).await.unwrap();
        assert!(db.get_position(loc).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn history_for_unindexed_file() {
        let db = Database::open_in_memory().await.unwrap();
        let id = db
            .start_history("https://example.com/stream.m3u8", Some("Stream"))
            .await
            .unwrap();
        db.finish_history(id, 30_000, None, false, Some("Live"))
            .await
            .unwrap();
        let h = db.recent_history(5).await.unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(
            h[0].title.as_deref(),
            Some("Live"),
            "final title replaces the initial one"
        );
        assert_eq!(h[0].position_ms, Some(30_000));
        assert!(h[0].file_id.is_none());
    }
}
