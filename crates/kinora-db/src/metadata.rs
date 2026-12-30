//! Storage for online metadata: the provider response cache, applying
//! matched metadata to items (respecting the user's locked fields) and the
//! queries the matcher needs.

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::media::sort_title;
use crate::{Database, DbError, DbResult, now};

/// Metadata for one item, as a provider delivered it. `None` leaves a field
/// unchanged; locked fields are never touched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemMetadata {
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub release_date: Option<String>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub rating: Option<f64>,
    pub content_rating: Option<String>,
    pub genres: Option<Vec<String>>,
    /// Replaces existing credits when non-empty.
    pub credits: Vec<CreditInput>,
    /// (provider, id) pairs, e.g. ("tmdb", "603"), ("imdb", "tt0133093").
    pub external_ids: Vec<(String, String)>,
    /// The provider's series the item belongs to (a TMDB collection).
    pub collection: Option<ProviderCollection>,
}

/// A film series as a provider names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderCollection {
    pub provider: String,
    pub external_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreditInput {
    pub name: String,
    /// actor, director, writer, producer, composer, creator or artist.
    pub role: String,
    pub character: Option<String>,
    /// The person's id at `provider`, so the same person is stored once.
    pub provider: Option<String>,
    pub external_id: Option<String>,
}

/// An item the matcher should look up.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MatchTarget {
    pub id: i64,
    pub library_id: i64,
    pub kind: String,
    pub title: String,
    pub year: Option<i64>,
    /// The artist, for albums.
    pub parent_title: Option<String>,
}

/// A child of a show (season or episode) addressed by its numbers.
/// The selected artwork of one kind for an item.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedArtwork {
    pub source: String,
    pub remote_url: Option<String>,
    /// Relative to the data folder.
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct NumberedChild {
    pub id: i64,
    pub kind: String,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
}

/// Keep an item's current title (and year) as an alias before renaming it,
/// so that files named the old way still find the item.
pub(crate) async fn remember_alias(conn: &mut SqliteConnection, item_id: i64) -> DbResult<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO item_aliases (item_id, alias, year)
         SELECT id, title, year FROM media_items WHERE id = ? AND kind IN ('movie','show','artist','album')",
    )
    .bind(item_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

impl Database {
    /// A cached provider response, if present and not expired.
    pub async fn cache_get(&self, provider: &str, key: &str) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT response FROM metadata_cache WHERE provider = ? AND request_key = ? AND expires_at > ?",
        )
        .bind(provider)
        .bind(key)
        .bind(now())
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn cache_put(
        &self,
        provider: &str,
        key: &str,
        response: &str,
        ttl_secs: i64,
    ) -> DbResult<()> {
        use std::sync::atomic::Ordering;
        const SWEEP: usize = 4 * 1024 * 1024;
        // A refresh can return an unusually large document. Use it for
        // matching, but don't leave the earlier response in the cache.
        if response.len() > SWEEP {
            sqlx::query("DELETE FROM metadata_cache WHERE provider = ? AND request_key = ?")
                .bind(provider)
                .bind(key)
                .execute(&self.pool)
                .await?;
            return Ok(());
        }
        let ts = now();
        sqlx::query(
            "INSERT INTO metadata_cache (provider, request_key, response, fetched_at, expires_at) VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(provider, request_key) DO UPDATE SET response = excluded.response,
                 fetched_at = excluded.fetched_at, expires_at = excluded.expires_at",
        )
        .bind(provider)
        .bind(key)
        .bind(response)
        .bind(ts)
        .bind(ts.saturating_add(ttl_secs))
        .execute(&self.pool)
        .await?;
        // First write after open, then every 4 MiB or 128 small replies.
        // Do not scan the cache at startup or on every metadata lookup.
        let weight = response.len().max(SWEEP / 128);
        let before = self.cache_bytes.fetch_add(weight, Ordering::Relaxed);
        if before == 0 || before % SWEEP + weight >= SWEEP {
            self.trim_metadata_cache(4096, 64 * 1024 * 1024).await?;
        }
        Ok(())
    }

    async fn trim_metadata_cache(&self, entries: i64, bytes: i64) -> DbResult<()> {
        self.cache_purge_expired().await?;
        // Measure UTF-8 bytes, not characters. Only this disposable HTTP
        // cache is affected. Matched library data lives in other tables.
        sqlx::query(
            "DELETE FROM metadata_cache WHERE rowid IN (
                 SELECT id FROM (
                     SELECT rowid AS id, ROW_NUMBER() OVER recent AS n,
                            SUM(length(CAST(response AS BLOB))) OVER recent AS used
                     FROM metadata_cache WINDOW recent AS (ORDER BY fetched_at DESC, rowid DESC)
                 ) WHERE n > ? OR used > ?
             )",
        )
        .bind(entries)
        .bind(bytes)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Drop expired cache entries. Returns how many were removed.
    pub async fn cache_purge_expired(&self) -> DbResult<u64> {
        Ok(
            sqlx::query("DELETE FROM metadata_cache WHERE expires_at <= ?")
                .bind(now())
                .execute(&self.pool)
                .await?
                .rows_affected(),
        )
    }

    /// Items the matcher should look up: movies, shows, albums and artists
    /// that are unmatched and were not tried yet (or every unmatched or failed
    /// one with `retry`).
    pub async fn match_targets(&self, library_id: i64, retry: bool) -> DbResult<Vec<MatchTarget>> {
        Ok(sqlx::query_as(
            "SELECT i.id, i.library_id, i.kind, i.title, i.year, p.title AS parent_title
             FROM media_items i LEFT JOIN media_items p ON p.id = i.parent_id
             WHERE i.library_id = ?1 AND i.kind IN ('movie','show','album','artist')
               AND (i.match_status = 'unmatched' AND (i.match_attempted_at IS NULL OR ?2)
                    OR (?2 AND i.match_status = 'failed'))
             ORDER BY i.added_at DESC",
        )
        .bind(library_id)
        .bind(retry)
        .fetch_all(&self.pool)
        .await?)
    }

    /// One item as a match target, for a manual refresh or fix-match.
    pub async fn match_target(&self, item_id: i64) -> DbResult<MatchTarget> {
        sqlx::query_as(
            "SELECT i.id, i.library_id, i.kind, i.title, i.year, p.title AS parent_title
             FROM media_items i LEFT JOIN media_items p ON p.id = i.parent_id WHERE i.id = ?",
        )
        .bind(item_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("item", item_id))
    }

    /// Record that matching ran for an item and how it ended
    /// (`matched`, `failed` or `unmatched` to try again later).
    pub async fn mark_match_attempt(&self, item_id: i64, status: &str) -> DbResult<()> {
        sqlx::query(
            "UPDATE media_items SET match_status = CASE WHEN match_status = 'manual' THEN 'manual' ELSE ?1 END,
                 match_attempted_at = ?2 WHERE id = ?3",
        )
        .bind(status)
        .bind(now())
        .bind(item_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A provider answered with something that cannot be read (malformed JSON,
    /// an error status). That says nothing about the item, so it is left
    /// `unmatched` and un-attempted rather than `failed`: the next run tries
    /// it again. A manual match is kept.
    pub async fn mark_unreadable_answer(&self, item_id: i64) -> DbResult<()> {
        sqlx::query(
            "UPDATE media_items SET match_status = CASE WHEN match_status = 'manual' THEN 'manual' ELSE 'unmatched' END,
                 match_attempted_at = NULL WHERE id = ?",
        )
        .bind(item_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The user chose this item's match: automatic runs leave it alone.
    pub async fn mark_manual_match(&self, item_id: i64) -> DbResult<()> {
        sqlx::query(
            "UPDATE media_items SET match_status = 'manual', match_attempted_at = ?1 WHERE id = ?2",
        )
        .bind(now())
        .bind(item_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Seasons and episodes below a show, by number.
    pub async fn numbered_children(&self, show_id: i64) -> DbResult<Vec<NumberedChild>> {
        Ok(sqlx::query_as(
            "SELECT id, kind, season_number, episode_number FROM media_items WHERE parent_id = ?1 AND kind = 'season'
             UNION ALL
             SELECT e.id, e.kind, e.season_number, e.episode_number FROM media_items e
               JOIN media_items s ON s.id = e.parent_id WHERE s.parent_id = ?1 AND e.kind = 'episode'",
        )
        .bind(show_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The item's id at a provider, if it has been matched there.
    pub async fn external_id(&self, item_id: i64, provider: &str) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT external_id FROM external_ids WHERE item_id = ? AND provider = ?",
        )
        .bind(item_id)
        .bind(provider)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Where the selected image of `kind` came from (`generated`, `local`, a
    /// provider name or `user`), if there is one.
    pub async fn artwork_source(&self, item_id: i64, kind: &str) -> DbResult<Option<String>> {
        Ok(self
            .selected_artwork(item_id, kind)
            .await?
            .map(|a| a.source))
    }

    /// The selected image of `kind`: source, remote URL and local path.
    pub async fn selected_artwork(
        &self,
        item_id: i64,
        kind: &str,
    ) -> DbResult<Option<SelectedArtwork>> {
        let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT source, remote_url, local_path FROM artwork WHERE item_id = ? AND kind = ? AND is_selected = 1",
        )
        .bind(item_id)
        .bind(kind)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(source, remote_url, local_path)| SelectedArtwork {
            source,
            remote_url,
            local_path,
        }))
    }

    /// Apply provider metadata to an item. Fields the user locked are left
    /// alone; a changed title keeps the old one as an alias. With
    /// `matched = true` the item is marked as matched.
    pub async fn apply_metadata(
        &self,
        item_id: i64,
        m: &ItemMetadata,
        matched: bool,
    ) -> DbResult<()> {
        self.apply_metadata_inner(item_id, m, matched, None).await
    }

    /// Apply metadata from a local NFO file. NFO fields are the user's own
    /// data: they replace what is there (even locked fields) and are then
    /// locked, so online providers do not overwrite them. Provider ids in
    /// the NFO are stored, so matching can use them directly. Returns false
    /// (and changes nothing) when `signature` matches the NFO applied last.
    pub async fn apply_local_metadata(
        &self,
        item_id: i64,
        m: &ItemMetadata,
        signature: &str,
    ) -> DbResult<bool> {
        let last: Option<Option<String>> =
            sqlx::query_scalar("SELECT nfo_signature FROM media_items WHERE id = ?")
                .bind(item_id)
                .fetch_optional(&self.pool)
                .await?;
        match last {
            None => return Err(DbError::not_found("item", item_id)),
            Some(Some(s)) if s == signature => return Ok(false),
            _ => {}
        }
        self.apply_metadata_inner(item_id, m, false, Some(signature))
            .await?;
        Ok(true)
    }

    async fn apply_metadata_inner(
        &self,
        item_id: i64,
        m: &ItemMetadata,
        matched: bool,
        nfo_signature: Option<&str>,
    ) -> DbResult<()> {
        // Fields an NFO provides override locks and become locked.
        let forced: Vec<&str> = if nfo_signature.is_some() {
            let mut f = vec![];
            let mut add = |present: bool, name: &'static str| {
                if present {
                    f.push(name);
                }
            };
            add(
                m.title.as_deref().is_some_and(|t| !t.trim().is_empty()),
                "title",
            );
            add(m.original_title.is_some(), "original_title");
            add(m.year.is_some(), "year");
            add(m.release_date.is_some(), "release_date");
            add(m.overview.is_some(), "overview");
            add(m.tagline.is_some(), "tagline");
            add(m.rating.is_some(), "rating");
            add(m.content_rating.is_some(), "content_rating");
            add(m.genres.as_ref().is_some_and(|g| !g.is_empty()), "genres");
            add(!m.credits.is_empty(), "credits");
            f
        } else {
            vec![]
        };
        let mut tx = self.write_tx().await?;
        let locked: String =
            sqlx::query_scalar("SELECT locked_fields FROM media_items WHERE id = ?")
                .bind(item_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| DbError::not_found("item", item_id))?;
        let mut locked: Vec<String> = serde_json::from_str(&locked).unwrap_or_default();
        let free = |f: &str| forced.contains(&f) || !locked.iter().any(|l| l == f);

        if let Some(t) = m.title.as_deref().map(str::trim).filter(|t| !t.is_empty())
            && free("title")
        {
            let current: String = sqlx::query_scalar("SELECT title FROM media_items WHERE id = ?")
                .bind(item_id)
                .fetch_one(&mut *tx)
                .await?;
            if current != t {
                remember_alias(&mut tx, item_id).await?;
                sqlx::query("UPDATE media_items SET title = ?, sort_title = ? WHERE id = ?")
                    .bind(t)
                    .bind(sort_title(t))
                    .bind(item_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        macro_rules! set {
            ($field:ident, $col:literal) => {
                if let Some(v) = &m.$field
                    && free($col)
                {
                    // Keep the old year as part of the alias before changing it.
                    if $col == "year" {
                        remember_alias(&mut tx, item_id).await?;
                    }
                    sqlx::query(concat!(
                        "UPDATE media_items SET ",
                        $col,
                        " = ? WHERE id = ?"
                    ))
                    .bind(v.clone())
                    .bind(item_id)
                    .execute(&mut *tx)
                    .await?;
                }
            };
        }
        set!(original_title, "original_title");
        set!(year, "year");
        set!(release_date, "release_date");
        set!(overview, "overview");
        set!(tagline, "tagline");
        set!(rating, "rating");
        set!(content_rating, "content_rating");

        if let Some(genres) = &m.genres
            && free("genres")
            && !genres.is_empty()
        {
            sqlx::query("DELETE FROM item_genres WHERE item_id = ?")
                .bind(item_id)
                .execute(&mut *tx)
                .await?;
            for g in genres.iter().map(|g| g.trim()).filter(|g| !g.is_empty()) {
                sqlx::query("INSERT OR IGNORE INTO genres (name) VALUES (?)")
                    .bind(g)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT OR IGNORE INTO item_genres (item_id, genre_id) SELECT ?, id FROM genres WHERE name = ?")
                    .bind(item_id)
                    .bind(g)
                    .execute(&mut *tx)
                    .await?;
            }
        }

        if !m.credits.is_empty() && free("credits") {
            sqlx::query("DELETE FROM credits WHERE item_id = ?")
                .bind(item_id)
                .execute(&mut *tx)
                .await?;
            for (position, c) in m.credits.iter().enumerate() {
                let person: i64 = match (&c.provider, &c.external_id) {
                    (Some(p), Some(x)) => {
                        sqlx::query_scalar(
                            "INSERT INTO people (name, provider, external_id) VALUES (?, ?, ?)
                             ON CONFLICT(provider, external_id) DO UPDATE SET name = excluded.name RETURNING id",
                        )
                        .bind(&c.name)
                        .bind(p)
                        .bind(x)
                        .fetch_one(&mut *tx)
                        .await?
                    }
                    _ => {
                        let existing: Option<i64> =
                            sqlx::query_scalar("SELECT id FROM people WHERE name = ? AND provider IS NULL")
                                .bind(&c.name)
                                .fetch_optional(&mut *tx)
                                .await?;
                        match existing {
                            Some(id) => id,
                            None => {
                                sqlx::query_scalar("INSERT INTO people (name) VALUES (?) RETURNING id")
                                    .bind(&c.name)
                                    .fetch_one(&mut *tx)
                                    .await?
                            }
                        }
                    }
                };
                sqlx::query(
                    "INSERT OR IGNORE INTO credits (item_id, person_id, role, character, position) VALUES (?, ?, ?, ?, ?)",
                )
                .bind(item_id)
                .bind(person)
                .bind(&c.role)
                .bind(&c.character)
                .bind(position as i64)
                .execute(&mut *tx)
                .await?;
            }
        }

        for (provider, id) in &m.external_ids {
            sqlx::query(
                "INSERT INTO external_ids (item_id, provider, external_id) VALUES (?, ?, ?)
                 ON CONFLICT(item_id, provider) DO UPDATE SET external_id = excluded.external_id",
            )
            .bind(item_id)
            .bind(provider)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }

        if let Some(c) = &m.collection {
            join_provider_collection(&mut tx, item_id, c).await?;
        }

        if let Some(sig) = nfo_signature {
            for f in &forced {
                if !locked.iter().any(|l| l == f) {
                    locked.push(f.to_string());
                }
            }
            sqlx::query("UPDATE media_items SET locked_fields = ?, nfo_signature = ? WHERE id = ?")
                .bind(serde_json::to_string(&locked)?)
                .bind(sig)
                .bind(item_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            return Ok(());
        }

        let ts = now();
        sqlx::query(
            "UPDATE media_items SET metadata_updated_at = ?1, updated_at = ?1, match_attempted_at = ?1,
                 match_status = CASE WHEN ?2 AND match_status <> 'manual' THEN 'matched' ELSE match_status END
             WHERE id = ?3",
        )
        .bind(ts)
        .bind(matched)
        .bind(item_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Forget a match: drop external ids and mark the item unmatched so it
    /// can be matched again (fix match). Edited fields stay as they are.
    pub async fn clear_match(&self, item_id: i64) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query("DELETE FROM external_ids WHERE item_id = ?")
            .bind(item_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM collection_items WHERE item_id = ?
               AND collection_id IN (SELECT id FROM collections WHERE kind = 'provider')",
        )
        .bind(item_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE media_items SET match_status = CASE WHEN match_status = 'manual' THEN 'manual' ELSE 'unmatched' END,
                 match_attempted_at = NULL WHERE id = ?",
        )
        .bind(item_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Put an item into a provider collection, creating the collection the
/// first time (a name the user changed is kept), and take it out of the
/// same provider's other collections. Items are ordered by year.
async fn join_provider_collection(
    tx: &mut sqlx::SqliteConnection,
    item_id: i64,
    c: &ProviderCollection,
) -> DbResult<()> {
    let name = c.name.trim();
    if name.is_empty() || c.external_id.trim().is_empty() {
        return Ok(());
    }
    let ts = now();
    sqlx::query(
        "INSERT INTO collections (name, kind, provider, external_id, created_at, updated_at)
         VALUES (?1, 'provider', ?2, ?3, ?4, ?4)
         ON CONFLICT (provider, external_id) WHERE provider IS NOT NULL DO NOTHING",
    )
    .bind(name)
    .bind(&c.provider)
    .bind(&c.external_id)
    .bind(ts)
    .execute(&mut *tx)
    .await?;
    let id: i64 =
        sqlx::query_scalar("SELECT id FROM collections WHERE provider = ? AND external_id = ?")
            .bind(&c.provider)
            .bind(&c.external_id)
            .fetch_one(&mut *tx)
            .await?;
    sqlx::query(
        "DELETE FROM collection_items WHERE item_id = ?1 AND collection_id IN
           (SELECT id FROM collections WHERE provider = ?2 AND id <> ?3)",
    )
    .bind(item_id)
    .bind(&c.provider)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO collection_items (collection_id, item_id, position)
         SELECT ?1, id, COALESCE(year, 9999) FROM media_items WHERE id = ?2
         ON CONFLICT (collection_id, item_id) DO UPDATE SET position = excluded.position",
    )
    .bind(id)
    .bind(item_id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cache_keeps_the_newest_valid_responses_within_both_limits() {
        let db = Database::open_in_memory().await.unwrap();
        for key in ["1", "2", "3", "4"] {
            db.cache_put("test", key, "ö", 3600).await.unwrap();
        }
        db.cache_put("test", "expired", "old", -1).await.unwrap();
        db.trim_metadata_cache(3, 100).await.unwrap();
        assert_eq!(db.cache_purge_expired().await.unwrap(), 0);
        assert!(db.cache_get("test", "1").await.unwrap().is_none());
        assert!(db.cache_get("test", "2").await.unwrap().is_some());
        db.trim_metadata_cache(3, 4).await.unwrap();
        assert!(db.cache_get("test", "2").await.unwrap().is_none());
        for key in ["3", "4"] {
            assert_eq!(
                db.cache_get("test", key).await.unwrap().as_deref(),
                Some("ö")
            );
        }
        db.cache_put("test", "4", &"x".repeat(4 * 1024 * 1024 + 1), 3600)
            .await
            .unwrap();
        assert!(db.cache_get("test", "4").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn normal_writes_collect_expired_entries_across_user_handles() {
        let db = Database::open_in_memory().await.unwrap();
        db.cache_put("test", "one", "{}", 1000).await.unwrap();
        db.cache_put("test", "expired", "old", -1).await.unwrap();
        for _ in 2..128 {
            db.for_user(2)
                .cache_put("test", "again", "{}", 1000)
                .await
                .unwrap();
        }
        assert_eq!(db.cache_purge_expired().await.unwrap(), 0);
        assert!(db.cache_get("test", "one").await.unwrap().is_some());
    }
}
