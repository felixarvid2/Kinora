//! Media files, their streams, and the library items they belong to.

use sqlx::{QueryBuilder, Sqlite, SqliteConnection};

use crate::{Database, DbError, DbResult, now};

/// A file as the scanner last saw it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct KnownFile {
    pub id: i64,
    pub path: String,
    pub size_bytes: i64,
    pub modified_at: i64,
    pub missing_since: Option<i64>,
    pub linked: bool,
}

/// Technical facts about a file to store.
#[derive(Debug, Clone, Default)]
pub struct FileRecord {
    pub library_id: i64,
    pub folder_id: Option<i64>,
    pub path: String,
    pub size_bytes: i64,
    pub modified_at: i64,
    /// `video` or `audio`.
    pub kind: String,
    pub container: Option<String>,
    pub duration_ms: Option<i64>,
    pub bitrate: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub probe_json: Option<String>,
    pub streams: Vec<StreamRecord>,
    pub subtitles: Vec<SubtitleRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StreamRecord {
    pub stream_index: i64,
    pub kind: String,
    pub codec: Option<String>,
    pub profile: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub frame_rate: Option<f64>,
    pub hdr: Option<String>,
    pub channels: Option<i64>,
    pub channel_layout: Option<String>,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub is_default: bool,
    pub is_forced: bool,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleRecord {
    pub path: String,
    pub format: String,
    pub language: Option<String>,
    pub is_forced: bool,
}

/// Where an identified file belongs in the item hierarchy.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemPlacement {
    Movie {
        title: String,
        year: Option<i32>,
    },
    Episode {
        show: String,
        show_year: Option<i32>,
        season: i32,
        episode: i32,
        episode_end: Option<i32>,
        title: Option<String>,
    },
    Track {
        artist: String,
        album: String,
        title: String,
        track: Option<i32>,
        disc: Option<i32>,
        year: Option<i32>,
        genre: Option<String>,
    },
    Video {
        title: String,
        year: Option<i32>,
    },
}

/// Title used for sorting: lowercase, without a leading article.
pub fn sort_title(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article)
            && !rest.is_empty()
        {
            return rest.to_string();
        }
    }
    lower
}

impl Database {
    /// Files previously indexed from one library folder.
    pub async fn files_in_folder(&self, folder_id: i64) -> DbResult<Vec<KnownFile>> {
        Ok(sqlx::query_as(
            "SELECT f.id, f.path, f.size_bytes, f.modified_at, f.missing_since,
                    EXISTS(SELECT 1 FROM media_item_files m WHERE m.file_id = f.id) AS linked
             FROM media_files f WHERE f.folder_id = ?",
        )
        .bind(folder_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Insert or update a file with its streams and subtitles. Returns its id.
    pub async fn upsert_file(&self, f: &FileRecord) -> DbResult<i64> {
        let mut tx = self.write_tx().await?;
        let ts = now();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO media_files (library_id, folder_id, path, size_bytes, modified_at, kind, container, duration_ms,
                 bitrate, width, height, probe_json, probed_at, missing_since, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, NULL, ?13)
             ON CONFLICT(path) DO UPDATE SET
                 library_id = excluded.library_id, folder_id = excluded.folder_id, size_bytes = excluded.size_bytes,
                 modified_at = excluded.modified_at, kind = excluded.kind, container = excluded.container,
                 duration_ms = excluded.duration_ms, bitrate = excluded.bitrate, width = excluded.width,
                 height = excluded.height, probe_json = excluded.probe_json, probed_at = excluded.probed_at,
                 missing_since = NULL
             RETURNING id",
        )
        .bind(f.library_id)
        .bind(f.folder_id)
        .bind(&f.path)
        .bind(f.size_bytes)
        .bind(f.modified_at)
        .bind(&f.kind)
        .bind(&f.container)
        .bind(f.duration_ms)
        .bind(f.bitrate)
        .bind(f.width)
        .bind(f.height)
        .bind(&f.probe_json)
        .bind(ts)
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM media_streams WHERE file_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for s in &f.streams {
            sqlx::query(
                "INSERT INTO media_streams (file_id, stream_index, kind, codec, profile, language, title, width, height,
                     frame_rate, hdr, channels, channel_layout, sample_rate, bit_depth, is_default, is_forced)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(s.stream_index)
            .bind(&s.kind)
            .bind(&s.codec)
            .bind(&s.profile)
            .bind(&s.language)
            .bind(&s.title)
            .bind(s.width)
            .bind(s.height)
            .bind(s.frame_rate)
            .bind(&s.hdr)
            .bind(s.channels)
            .bind(&s.channel_layout)
            .bind(s.sample_rate)
            .bind(s.bit_depth)
            .bind(s.is_default)
            .bind(s.is_forced)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM external_subtitles WHERE file_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for s in &f.subtitles {
            sqlx::query(
                "INSERT INTO external_subtitles (file_id, path, format, language, is_forced) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(path) DO UPDATE SET file_id = excluded.file_id, format = excluded.format,
                     language = excluded.language, is_forced = excluded.is_forced",
            )
            .bind(id)
            .bind(&s.path)
            .bind(&s.format)
            .bind(&s.language)
            .bind(s.is_forced)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    /// Update only size and mtime (unchanged content after a touch) and clear `missing_since`.
    pub async fn touch_file(
        &self,
        file_id: i64,
        size_bytes: i64,
        modified_at: i64,
    ) -> DbResult<()> {
        sqlx::query("UPDATE media_files SET size_bytes = ?, modified_at = ?, missing_since = NULL WHERE id = ?")
            .bind(size_bytes)
            .bind(modified_at)
            .bind(file_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Flag files that a scan no longer found. Their items stay (with watch
    /// state) so an unplugged drive does not wipe the library.
    pub async fn mark_files_missing(&self, file_ids: &[i64]) -> DbResult<()> {
        if file_ids.is_empty() {
            return Ok(());
        }
        let mut q: QueryBuilder<Sqlite> =
            QueryBuilder::new("UPDATE media_files SET missing_since = ");
        q.push_bind(now())
            .push(" WHERE missing_since IS NULL AND id IN (");
        let mut sep = q.separated(", ");
        for id in file_ids {
            sep.push_bind(id);
        }
        q.push(")");
        q.build().execute(&self.pool).await?;
        Ok(())
    }

    /// Place a file in the item hierarchy (creating parents as needed) and link it.
    /// Returns the id of the leaf item (movie, episode, track or video).
    pub async fn place_file(
        &self,
        library_id: i64,
        file_id: i64,
        placement: &ItemPlacement,
    ) -> DbResult<i64> {
        let mut tx = self.write_tx().await?;
        let duration: Option<i64> =
            sqlx::query_scalar("SELECT duration_ms FROM media_files WHERE id = ?")
                .bind(file_id)
                .fetch_optional(&mut *tx)
                .await?
                .flatten();
        let item = match placement {
            ItemPlacement::Movie { title, year } => {
                let key = ItemKey {
                    kind: "movie",
                    parent: None,
                    title,
                    year: *year,
                    number: None,
                    disc: None,
                };
                let id = find_or_create(&mut tx, library_id, &key).await?;
                set_runtime(&mut tx, id, duration).await?;
                id
            }
            ItemPlacement::Episode {
                show,
                show_year,
                season,
                episode,
                episode_end,
                title,
            } => {
                let show_id = find_or_create(
                    &mut tx,
                    library_id,
                    &ItemKey {
                        kind: "show",
                        parent: None,
                        title: show,
                        year: *show_year,
                        number: None,
                        disc: None,
                    },
                )
                .await?;
                let season_title = if *season == 0 {
                    "Specials".to_string()
                } else {
                    format!("Season {season}")
                };
                let season_id = find_or_create(
                    &mut tx,
                    library_id,
                    &ItemKey {
                        kind: "season",
                        parent: Some(show_id),
                        title: &season_title,
                        year: None,
                        number: Some(*season),
                        disc: None,
                    },
                )
                .await?;
                let ep_title = title
                    .clone()
                    .unwrap_or_else(|| format!("Episode {episode}"));
                let id = find_or_create(
                    &mut tx,
                    library_id,
                    &ItemKey {
                        kind: "episode",
                        parent: Some(season_id),
                        title: &ep_title,
                        year: None,
                        number: Some(*episode),
                        disc: None,
                    },
                )
                .await?;
                sqlx::query(
                    "UPDATE media_items SET season_number = ?, episode_number_end = ? WHERE id = ?",
                )
                .bind(season)
                .bind(episode_end)
                .bind(id)
                .execute(&mut *tx)
                .await?;
                set_runtime(&mut tx, id, duration).await?;
                id
            }
            ItemPlacement::Track {
                artist,
                album,
                title,
                track,
                disc,
                year,
                genre,
            } => {
                let artist_id = find_or_create(
                    &mut tx,
                    library_id,
                    &ItemKey {
                        kind: "artist",
                        parent: None,
                        title: artist,
                        year: None,
                        number: None,
                        disc: None,
                    },
                )
                .await?;
                let album_id = find_or_create(
                    &mut tx,
                    library_id,
                    &ItemKey {
                        kind: "album",
                        parent: Some(artist_id),
                        title: album,
                        year: *year,
                        number: None,
                        disc: None,
                    },
                )
                .await?;
                let id = find_or_create(
                    &mut tx,
                    library_id,
                    &ItemKey {
                        kind: "track",
                        parent: Some(album_id),
                        title,
                        year: *year,
                        number: *track,
                        disc: *disc,
                    },
                )
                .await?;
                set_runtime(&mut tx, id, duration).await?;
                if let Some(g) = genre.as_deref().filter(|g| !g.trim().is_empty()) {
                    add_genre(&mut tx, id, g).await?;
                    add_genre(&mut tx, album_id, g).await?;
                }
                id
            }
            ItemPlacement::Video { title, year } => {
                // Loose videos are one item per file, even when titles repeat.
                let ts = now();
                let id: i64 = sqlx::query_scalar(
                    "INSERT INTO media_items (library_id, kind, title, sort_title, year, runtime_ms, added_at, updated_at)
                     VALUES (?, 'video', ?, ?, ?, ?, ?, ?) RETURNING id",
                )
                .bind(library_id)
                .bind(title)
                .bind(sort_title(title))
                .bind(year)
                .bind(duration)
                .bind(ts)
                .bind(ts)
                .fetch_one(&mut *tx)
                .await?;
                id
            }
        };
        sqlx::query("INSERT OR IGNORE INTO media_item_files (item_id, file_id) VALUES (?, ?)")
            .bind(item)
            .bind(file_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(item)
    }

    /// Remove items that no longer have any file below them (after files
    /// were deleted, e.g. a folder was removed from a library).
    pub async fn prune_empty_items(&self, library_id: i64) -> DbResult<u64> {
        let mut removed = 0;
        // Leaves first, then parents whose children are gone; repeat until stable.
        loop {
            let done = sqlx::query(
                "DELETE FROM media_items WHERE library_id = ?1 AND (
                    (kind IN ('movie','episode','track','video')
                        AND NOT EXISTS (SELECT 1 FROM media_item_files m WHERE m.item_id = media_items.id))
                    OR (kind IN ('show','season','artist','album')
                        AND NOT EXISTS (SELECT 1 FROM media_items c WHERE c.parent_id = media_items.id)))",
            )
            .bind(library_id)
            .execute(&self.pool)
            .await?;
            if done.rows_affected() == 0 {
                return Ok(removed);
            }
            removed += done.rows_affected();
        }
    }

    /// Mark an item (and, for shows, seasons, artists and albums, everything
    /// below it) watched or unwatched.
    pub async fn set_watched(&self, item_id: i64, watched: bool) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        let ts = now();
        sqlx::query(
            "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION ALL SELECT m.id FROM media_items m JOIN tree ON m.parent_id = tree.id)
             INSERT INTO user_item_data (user_id, item_id, watched, play_count, last_played_at)
             SELECT ?2, id, ?3, CASE WHEN ?3 THEN 1 ELSE 0 END, CASE WHEN ?3 THEN ?4 END FROM tree
             WHERE true
             ON CONFLICT(user_id, item_id) DO UPDATE SET watched = excluded.watched,
                 play_count = CASE WHEN excluded.watched THEN MAX(play_count, 1) ELSE play_count END",
        )
        .bind(item_id)
        .bind(self.user_id)
        .bind(watched)
        .bind(ts)
        .execute(&mut *tx)
        .await?;
        if watched {
            // Watched items have nothing to resume.
            sqlx::query(
                "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION ALL SELECT m.id FROM media_items m JOIN tree ON m.parent_id = tree.id)
                 DELETE FROM playback_positions WHERE user_id = ?2 AND file_id IN
                     (SELECT file_id FROM media_item_files WHERE item_id IN (SELECT id FROM tree))",
            )
            .bind(item_id)
            .bind(self.user_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_favorite(&self, item_id: i64, favorite: bool) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO user_item_data (user_id, item_id, favorite) VALUES (?, ?, ?)
             ON CONFLICT(user_id, item_id) DO UPDATE SET favorite = excluded.favorite",
        )
        .bind(self.user_id)
        .bind(item_id)
        .bind(favorite)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Choose which file plays for an item with several versions; `None`
    /// goes back to the best one.
    pub async fn set_preferred_file(&self, item_id: i64, file_id: Option<i64>) -> DbResult<()> {
        if let Some(f) = file_id {
            let linked: Option<i64> = sqlx::query_scalar(
                "SELECT 1 FROM media_item_files WHERE item_id = ? AND file_id = ?",
            )
            .bind(item_id)
            .bind(f)
            .fetch_optional(&self.pool)
            .await?;
            if linked.is_none() {
                return Err(DbError::Invalid(format!(
                    "file {f} is not a version of item {item_id}"
                )));
            }
        }
        sqlx::query(
            "INSERT INTO user_item_data (user_id, item_id, preferred_file_id) VALUES (?, ?, ?)
             ON CONFLICT(user_id, item_id) DO UPDATE SET preferred_file_id = excluded.preferred_file_id",
        )
        .bind(self.user_id)
        .bind(item_id)
        .bind(file_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record a generated or downloaded image for an item and select it.
    /// `local_path` is relative to the data directory.
    pub async fn set_artwork(
        &self,
        item_id: i64,
        kind: &str,
        source: &str,
        local_path: &str,
        remote_url: Option<&str>,
    ) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query("UPDATE artwork SET is_selected = 0 WHERE item_id = ? AND kind = ?")
            .bind(item_id)
            .bind(kind)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO artwork (item_id, kind, source, remote_url, local_path, is_selected) VALUES (?, ?, ?, ?, ?, 1)")
            .bind(item_id)
            .bind(kind)
            .bind(source)
            .bind(remote_url)
            .bind(local_path)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Drop the user's chosen image of `kind` and select the newest earlier
    /// one (local, downloaded or generated) whose file still `exists`.
    /// Returns the paths of the dropped images, so their files can go.
    pub async fn reset_artwork(
        &self,
        item_id: i64,
        kind: &str,
        exists: impl Fn(&str) -> bool,
    ) -> DbResult<Vec<String>> {
        let mut tx = self.write_tx().await?;
        let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as(
            "SELECT id, source, local_path FROM artwork WHERE item_id = ? AND kind = ? ORDER BY id DESC",
        )
        .bind(item_id)
        .bind(kind)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM artwork WHERE item_id = ? AND kind = ? AND source = 'user'")
            .bind(item_id)
            .bind(kind)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE artwork SET is_selected = 0 WHERE item_id = ? AND kind = ?")
            .bind(item_id)
            .bind(kind)
            .execute(&mut *tx)
            .await?;
        let fallback = rows
            .iter()
            .find(|(_, source, path)| source != "user" && path.as_deref().is_some_and(&exists));
        if let Some((id, _, _)) = fallback {
            sqlx::query("UPDATE artwork SET is_selected = 1 WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        let mut dropped: Vec<String> = rows
            .into_iter()
            .filter(|(_, source, _)| source == "user")
            .filter_map(|(_, _, path)| path)
            .collect();
        dropped.dedup();
        Ok(dropped)
    }

    /// One present file per playable item of a library, with its parent and
    /// grandparent (season and show, album and artist), for finding artwork
    /// stored next to the media.
    pub async fn artwork_sources(&self, library_id: i64) -> DbResult<Vec<ArtworkSource>> {
        let rows: Vec<ArtworkSourceRow> = sqlx::query_as(
            "SELECT i.id, i.kind, MIN(f.path), p.id, p.kind, p.season_number, g.id, g.kind
             FROM media_items i
             JOIN media_item_files m ON m.item_id = i.id
             JOIN media_files f ON f.id = m.file_id AND f.missing_since IS NULL
             LEFT JOIN media_items p ON p.id = i.parent_id
             LEFT JOIN media_items g ON g.id = p.parent_id
             WHERE i.library_id = ? AND i.kind IN ('movie', 'video', 'episode', 'track')
             GROUP BY i.id",
        )
        .bind(library_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    item_id,
                    kind,
                    path,
                    parent_id,
                    parent_kind,
                    parent_season,
                    grand_id,
                    grand_kind,
                )| ArtworkSource {
                    item_id,
                    kind,
                    path,
                    parent: parent_id.zip(parent_kind),
                    parent_season,
                    grandparent: grand_id.zip(grand_kind),
                },
            )
            .collect())
    }

    /// Items with no selected image of `kind`, for thumbnail generation.
    pub async fn items_without_artwork(
        &self,
        library_id: i64,
        kinds: &[&str],
        art: &str,
    ) -> DbResult<Vec<(i64, String, Option<i64>)>> {
        let mut q: QueryBuilder<Sqlite> = QueryBuilder::new(
            "SELECT i.id, f.path, f.duration_ms FROM media_items i
             JOIN media_item_files m ON m.item_id = i.id JOIN media_files f ON f.id = m.file_id
             WHERE f.kind = 'video' AND f.missing_since IS NULL AND i.library_id = ",
        );
        q.push_bind(library_id).push(" AND i.kind IN (");
        let mut sep = q.separated(", ");
        for k in kinds {
            sep.push_bind(*k);
        }
        q.push(") AND NOT EXISTS (SELECT 1 FROM artwork a WHERE a.item_id = i.id AND a.is_selected = 1 AND a.kind = ")
            .push_bind(art.to_string())
            .push(") GROUP BY i.id");
        Ok(q.build_query_as().fetch_all(&self.pool).await?)
    }

    /// The file to play for an item: the chosen version if it is present,
    /// else the present file with the highest resolution.
    pub async fn playable_file(&self, item_id: i64) -> DbResult<(i64, String)> {
        let sql = format!(
            "SELECT f.id, f.path FROM media_item_files m JOIN media_files f ON f.id = m.file_id
             WHERE m.item_id = ? AND f.missing_since IS NULL
             ORDER BY {} LIMIT 1",
            crate::best_file_order(self.user_id)
        );
        sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(item_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| DbError::not_found("playable file for item", item_id))
    }
}

pub(crate) struct ItemKey<'a> {
    pub(crate) kind: &'static str,
    pub(crate) parent: Option<i64>,
    pub(crate) title: &'a str,
    pub(crate) year: Option<i32>,
    /// season, episode or track number
    pub(crate) number: Option<i32>,
    pub(crate) disc: Option<i32>,
}

/// Find an item by its natural key, or create it. Numbered children (seasons,
/// episodes) match on number; others match on title (case-insensitive) and,
/// for movies, year. A show also matches when one side has no year or they
/// are a year apart (a pilot, or a provider that counts differently), but
/// `Battlestar Galactica` from 1978 and from 2004 are two shows.
pub(crate) async fn find_or_create(
    conn: &mut SqliteConnection,
    library_id: i64,
    k: &ItemKey<'_>,
) -> DbResult<i64> {
    let existing: Option<i64> = match k.kind {
        "season" => {
            sqlx::query_scalar("SELECT id FROM media_items WHERE parent_id = ? AND kind = 'season' AND season_number = ?")
                .bind(k.parent)
                .bind(k.number)
                .fetch_optional(&mut *conn)
                .await?
        }
        "episode" => {
            sqlx::query_scalar("SELECT id FROM media_items WHERE parent_id = ? AND kind = 'episode' AND episode_number = ?")
                .bind(k.parent)
                .bind(k.number)
                .fetch_optional(&mut *conn)
                .await?
        }
        "track" => {
            sqlx::query_scalar(
                "SELECT id FROM media_items WHERE parent_id = ? AND kind = 'track'
                 AND COALESCE(disc_number, 1) = COALESCE(?, 1) AND COALESCE(track_number, -1) = COALESCE(?, -1)
                 AND title = ? COLLATE NOCASE",
            )
            .bind(k.parent)
            .bind(k.disc)
            .bind(k.number)
            .bind(k.title)
            .fetch_optional(&mut *conn)
            .await?
        }
        "movie" => {
            sqlx::query_scalar(
                "SELECT id FROM media_items i WHERE library_id = ?1 AND kind = 'movie' AND (
                   (title = ?2 COLLATE NOCASE AND COALESCE(year, -1) = COALESCE(?3, -1))
                   OR EXISTS (SELECT 1 FROM item_aliases a WHERE a.item_id = i.id AND a.alias = ?2
                              AND COALESCE(a.year, -1) = COALESCE(?3, -1)))
                 LIMIT 1",
            )
            .bind(library_id)
            .bind(k.title)
            .bind(k.year)
            .fetch_optional(&mut *conn)
            .await?
        }
        "show" => {
            sqlx::query_scalar(
                "SELECT i.id FROM media_items i
                 LEFT JOIN item_aliases a ON a.item_id = i.id AND a.alias = ?2
                 WHERE i.library_id = ?1 AND i.kind = 'show'
                   AND (i.title = ?2 COLLATE NOCASE OR a.alias IS NOT NULL)
                   AND (?3 IS NULL OR i.year IS NULL OR ABS(i.year - ?3) <= 1 OR a.year = ?3)
                 ORDER BY i.year IS ?3 OR a.year IS ?3 DESC, i.title = ?2 COLLATE NOCASE DESC, i.id
                 LIMIT 1",
            )
            .bind(library_id)
            .bind(k.title)
            .bind(k.year)
            .fetch_optional(&mut *conn)
            .await?
        }
        _ => {
            sqlx::query_scalar(
                "SELECT id FROM media_items i WHERE library_id = ?1 AND kind = ?2 AND parent_id IS ?3 AND (
                   title = ?4 COLLATE NOCASE
                   OR EXISTS (SELECT 1 FROM item_aliases a WHERE a.item_id = i.id AND a.alias = ?4))
                 ORDER BY title = ?4 COLLATE NOCASE DESC LIMIT 1",
            )
            .bind(library_id)
            .bind(k.kind)
            .bind(k.parent)
            .bind(k.title)
            .fetch_optional(&mut *conn)
            .await?
        }
    };
    if let Some(id) = existing {
        return Ok(id);
    }
    let ts = now();
    let (season, episode, track) = match k.kind {
        "season" => (k.number, None, None),
        "episode" => (None, k.number, None),
        "track" => (None, None, k.number),
        _ => (None, None, None),
    };
    Ok(sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, year, season_number, episode_number,
             track_number, disc_number, added_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(library_id)
    .bind(k.kind)
    .bind(k.parent)
    .bind(k.title)
    .bind(sort_title(k.title))
    .bind(k.year)
    .bind(season)
    .bind(episode)
    .bind(track)
    .bind(k.disc)
    .bind(ts)
    .bind(ts)
    .fetch_one(&mut *conn)
    .await?)
}

async fn set_runtime(
    conn: &mut SqliteConnection,
    item_id: i64,
    duration: Option<i64>,
) -> DbResult<()> {
    sqlx::query("UPDATE media_items SET runtime_ms = COALESCE(runtime_ms, ?) WHERE id = ?")
        .bind(duration)
        .bind(item_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn add_genre(conn: &mut SqliteConnection, item_id: i64, name: &str) -> DbResult<()> {
    sqlx::query("INSERT OR IGNORE INTO genres (name) VALUES (?)")
        .bind(name.trim())
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT OR IGNORE INTO item_genres (item_id, genre_id) SELECT ?, id FROM genres WHERE name = ?")
        .bind(item_id)
        .bind(name.trim())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

type ArtworkSourceRow = (
    i64,
    String,
    String,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<String>,
);

/// A playable item's file and its containers; see [`Database::artwork_sources`].
#[derive(Debug, Clone, PartialEq)]
pub struct ArtworkSource {
    pub item_id: i64,
    pub kind: String,
    pub path: String,
    /// (id, kind) of the season or album.
    pub parent: Option<(i64, String)>,
    pub parent_season: Option<i64>,
    /// (id, kind) of the show or artist.
    pub grandparent: Option<(i64, String)>,
}
