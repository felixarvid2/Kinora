//! Correcting how files were grouped into items: merging duplicates,
//! splitting a wrongly grouped version into its own item, and moving an
//! episode to another show. Scans only place files that are not linked to
//! an item yet, so these corrections survive rescans.

use sqlx::SqliteConnection;

use crate::media::{ItemKey, find_or_create};
use crate::{Database, DbError, DbResult, now};

/// Kinds that can be merged with another item of the same kind.
const MERGEABLE: [&str; 8] = [
    "movie", "video", "show", "season", "episode", "artist", "album", "track",
];

#[derive(sqlx::FromRow)]
struct Node {
    id: i64,
    library_id: i64,
    kind: String,
    parent_id: Option<i64>,
    title: String,
    year: Option<i64>,
    season_number: Option<i64>,
    episode_number: Option<i64>,
    track_number: Option<i64>,
    disc_number: Option<i64>,
}

const NODE: &str = "SELECT id, library_id, kind, parent_id, title, year, season_number, episode_number, track_number, disc_number FROM media_items";

async fn node(conn: &mut SqliteConnection, id: i64) -> DbResult<Node> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{NODE} WHERE id = ?")))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| DbError::not_found("item", id))
}

async fn children(conn: &mut SqliteConnection, id: i64) -> DbResult<Vec<Node>> {
    Ok(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{NODE} WHERE parent_id = ?")))
            .bind(id)
            .fetch_all(&mut *conn)
            .await?,
    )
}

/// Whether two children of merged parents are the same thing: the same
/// season, episode or track number, or the same album title.
fn same_child(a: &Node, b: &Node) -> bool {
    if a.kind != b.kind {
        return false;
    }
    match a.kind.as_str() {
        "season" => a.season_number == b.season_number,
        "episode" => a.episode_number.is_some() && a.episode_number == b.episode_number,
        "track" => match (a.track_number, b.track_number) {
            (Some(x), Some(y)) => {
                x == y && a.disc_number.unwrap_or(1) == b.disc_number.unwrap_or(1)
            }
            _ => a.title.eq_ignore_ascii_case(&b.title),
        },
        _ => a.title.eq_ignore_ascii_case(&b.title),
    }
}

impl Database {
    /// Merge `source` into `target` (same library and kind). Files, watch
    /// state, list memberships, history, provider ids and genres move to
    /// `target`; children of shows, seasons, artists and albums are merged
    /// by number or title, or moved over. `source` is then deleted, and its
    /// title is remembered so files named like it join `target` later.
    /// `target` keeps its own title, details, artwork and locked fields;
    /// those of `source` go with it. Seasons merge only with a season of the
    /// same number: their episodes are matched by number, so two different
    /// seasons would turn different episodes into versions of one.
    pub async fn merge_items(&self, target: i64, source: i64) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        merge(&mut tx, target, source).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Give one file of a movie or video its own item (two different films
    /// that were grouped as versions). The new item starts with the same
    /// title and year, unmatched, so it can be corrected or matched.
    /// Returns its id.
    pub async fn split_file(&self, item_id: i64, file_id: i64) -> DbResult<i64> {
        let mut tx = self.write_tx().await?;
        let item = node(&mut tx, item_id).await?;
        if !matches!(item.kind.as_str(), "movie" | "video") {
            return Err(DbError::Invalid(format!(
                "files of {} items cannot be split off",
                item.kind
            )));
        }
        let files: Vec<i64> =
            sqlx::query_scalar("SELECT file_id FROM media_item_files WHERE item_id = ?")
                .bind(item_id)
                .fetch_all(&mut *tx)
                .await?;
        if !files.contains(&file_id) {
            return Err(DbError::Invalid(format!(
                "file {file_id} is not a version of item {item_id}"
            )));
        }
        if files.len() < 2 {
            return Err(DbError::Invalid(
                "the item has only this file; there is nothing to split".into(),
            ));
        }
        let ts = now();
        let new_id: i64 = sqlx::query_scalar(
            "INSERT INTO media_items (library_id, kind, title, sort_title, year, runtime_ms, added_at, updated_at)
             SELECT library_id, kind, title, sort_title, year, (SELECT duration_ms FROM media_files WHERE id = ?2), ?3, ?3
             FROM media_items WHERE id = ?1 RETURNING id",
        )
        .bind(item_id)
        .bind(file_id)
        .bind(ts)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("UPDATE media_item_files SET item_id = ? WHERE item_id = ? AND file_id = ?")
            .bind(new_id)
            .bind(item_id)
            .bind(file_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE user_item_data SET preferred_file_id = NULL WHERE item_id = ? AND preferred_file_id = ?")
            .bind(item_id)
            .bind(file_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(new_id)
    }

    /// Move an episode to season `season`, episode `episode` of `show`
    /// (in the same library). The season is created if needed; if that
    /// episode exists already, the two are merged and the one already there
    /// keeps its details. A file with several episodes (`S01E01E02`) keeps
    /// its length. Seasons and shows left empty are removed. Returns the episode's id afterwards.
    pub async fn move_episode(
        &self,
        episode_id: i64,
        show_id: i64,
        season: i32,
        episode: i32,
    ) -> DbResult<i64> {
        if season < 0 || episode < 0 {
            return Err(DbError::Invalid(
                "season and episode numbers cannot be negative".into(),
            ));
        }
        let mut tx = self.write_tx().await?;
        let ep = node(&mut tx, episode_id).await?;
        let show = node(&mut tx, show_id).await?;
        if ep.kind != "episode" || show.kind != "show" || ep.library_id != show.library_id {
            return Err(DbError::Invalid(
                "an episode can only move to a show in the same library".into(),
            ));
        }
        let season_title = if season == 0 {
            "Specials".to_string()
        } else {
            format!("Season {season}")
        };
        let season_id = find_or_create(
            &mut tx,
            show.library_id,
            &ItemKey {
                kind: "season",
                parent: Some(show_id),
                title: &season_title,
                year: None,
                number: Some(season),
                disc: None,
            },
        )
        .await?;
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM media_items WHERE parent_id = ? AND kind = 'episode' AND episode_number = ? AND id <> ?",
        )
        .bind(season_id)
        .bind(episode)
        .bind(episode_id)
        .fetch_optional(&mut *tx)
        .await?;
        let old_parent = ep.parent_id;
        sqlx::query(
            "UPDATE media_items SET parent_id = ?1, season_number = ?2, episode_number = ?3,
                 episode_number_end = ?3 + (episode_number_end - episode_number), updated_at = ?4
             WHERE id = ?5",
        )
        .bind(season_id)
        .bind(season)
        .bind(episode)
        .bind(now())
        .bind(episode_id)
        .execute(&mut *tx)
        .await?;
        // In the same transaction, so a failure never leaves two episodes with
        // one number.
        let result = match existing {
            Some(other) => {
                merge(&mut tx, other, episode_id).await?;
                other
            }
            None => episode_id,
        };
        tx.commit().await?;
        if old_parent.is_some() {
            self.prune_empty_items(show.library_id).await?;
        }
        Ok(result)
    }
}

/// [`Database::merge_items`] inside the caller's transaction.
async fn merge(conn: &mut SqliteConnection, target: i64, source: i64) -> DbResult<()> {
    if target == source {
        return Err(DbError::Invalid(
            "an item cannot be merged with itself".into(),
        ));
    }
    let t = node(conn, target).await?;
    let s = node(conn, source).await?;
    if t.library_id != s.library_id || t.kind != s.kind {
        return Err(DbError::Invalid(format!(
            "only items of the same kind in the same library can be merged ({} and {})",
            t.kind, s.kind
        )));
    }
    if !MERGEABLE.contains(&t.kind.as_str()) {
        return Err(DbError::Invalid(format!(
            "{} items cannot be merged",
            t.kind
        )));
    }
    if t.kind == "season" && t.season_number != s.season_number {
        return Err(DbError::Invalid(
            "only seasons with the same number can be merged; move the episodes instead".into(),
        ));
    }
    // The source's name becomes an alias of the target, as do its own aliases.
    if matches!(t.kind.as_str(), "movie" | "show" | "artist" | "album")
        && (!t.title.eq_ignore_ascii_case(&s.title) || t.year != s.year)
    {
        sqlx::query("INSERT OR IGNORE INTO item_aliases (item_id, alias, year) VALUES (?, ?, ?)")
            .bind(target)
            .bind(&s.title)
            .bind(s.year)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query("INSERT OR IGNORE INTO item_aliases (item_id, alias, year) SELECT ?, alias, year FROM item_aliases WHERE item_id = ?")
            .bind(target)
            .bind(source)
            .execute(&mut *conn)
            .await?;

    let mut pairs = vec![(target, source)];
    let mut merged = Vec::new();
    while let Some((t, s)) = pairs.pop() {
        move_state(conn, t, s).await?;
        let target_children = children(conn, t).await?;
        for c in children(conn, s).await? {
            match target_children.iter().find(|tc| same_child(tc, &c)) {
                Some(tc) => pairs.push((tc.id, c.id)),
                None => {
                    sqlx::query(
                        "UPDATE media_items SET parent_id = ?, updated_at = ? WHERE id = ?",
                    )
                    .bind(t)
                    .bind(now())
                    .bind(c.id)
                    .execute(&mut *conn)
                    .await?;
                }
            }
        }
        merged.push(s);
    }
    // Children first; the cascade would take them anyway.
    for id in merged.into_iter().rev() {
        sqlx::query("DELETE FROM media_items WHERE id = ?")
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query("UPDATE media_items SET updated_at = ? WHERE id = ?")
        .bind(now())
        .bind(target)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Move everything that hangs off `source` (other than its children) to
/// `target`.
async fn move_state(conn: &mut SqliteConnection, target: i64, source: i64) -> DbResult<()> {
    let statements: [&str; 7] = [
        "INSERT OR IGNORE INTO media_item_files (item_id, file_id) SELECT ?1, file_id FROM media_item_files WHERE item_id = ?2",
        "INSERT OR IGNORE INTO collection_items (collection_id, item_id, position) SELECT collection_id, ?1, position FROM collection_items WHERE item_id = ?2",
        "UPDATE playlist_entries SET item_id = ?1 WHERE item_id = ?2",
        "UPDATE watch_history SET item_id = ?1 WHERE item_id = ?2",
        "INSERT OR IGNORE INTO external_ids (item_id, provider, external_id) SELECT ?1, provider, external_id FROM external_ids WHERE item_id = ?2",
        "INSERT OR IGNORE INTO item_genres (item_id, genre_id) SELECT ?1, genre_id FROM item_genres WHERE item_id = ?2",
        // Watch state: watched or favourite on either side wins, play
        // counts add up, the target's own choices come first.
        "INSERT INTO user_item_data (user_id, item_id, watched, play_count, last_played_at, favorite, watch_later, user_rating, preferred_file_id)
         SELECT user_id, ?1, watched, play_count, last_played_at, favorite, watch_later, user_rating, preferred_file_id
         FROM user_item_data WHERE item_id = ?2
         ON CONFLICT (user_id, item_id) DO UPDATE SET
             watched = MAX(watched, excluded.watched),
             play_count = play_count + excluded.play_count,
             last_played_at = NULLIF(MAX(COALESCE(last_played_at, 0), COALESCE(excluded.last_played_at, 0)), 0),
             favorite = MAX(favorite, excluded.favorite),
             watch_later = MAX(watch_later, excluded.watch_later),
             user_rating = COALESCE(user_rating, excluded.user_rating),
             preferred_file_id = COALESCE(preferred_file_id, excluded.preferred_file_id)",
    ];
    for sql in statements {
        sqlx::query(sql)
            .bind(target)
            .bind(source)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query("DELETE FROM media_item_files WHERE item_id = ?")
        .bind(source)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
