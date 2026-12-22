//! Collections (groups of library items, hand-picked or defined by a
//! filter) and playlists (ordered entries, hand-made or defined by rules).
//! Smart collections and playlists store an [`ItemQuery`] and are evaluated
//! when read, so they follow the library without bookkeeping.

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::{Database, DbError, DbResult, ItemQuery, ItemSummary, now};

/// id, name, description, kind, filter_json, updated_at, provider
type CollectionRow = (
    i64,
    String,
    Option<String>,
    String,
    Option<String>,
    i64,
    Option<String>,
);
/// id, position, item_id, location, title
type EntryRow = (i64, i64, Option<i64>, Option<String>, Option<String>);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionSummary {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    /// `manual`, `smart` or `provider` (a film series from a provider).
    pub kind: String,
    /// For provider collections: where it came from, e.g. `tmdb`.
    pub provider: Option<String>,
    pub filter: Option<ItemQuery>,
    /// Every item it holds; a smart collection lists at most
    /// [`SMART_LIMIT`] of them.
    pub item_count: i64,
    /// Up to four posters for the tile.
    pub posters: Vec<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    pub id: i64,
    pub name: String,
    /// `standard` or `smart`.
    pub kind: String,
    pub rules: Option<ItemQuery>,
    /// Every entry; a smart playlist plays at most [`SMART_LIMIT`] of them,
    /// and `duration_ms` is the length of what plays.
    pub entry_count: i64,
    pub duration_ms: i64,
    pub updated_at: i64,
}

/// One entry of a playlist: a library item or a file/URL outside the
/// library.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry {
    /// None for entries of smart playlists (they are computed).
    pub id: Option<i64>,
    pub position: i64,
    pub item: Option<ItemSummary>,
    pub location: Option<String>,
    pub title: String,
}

/// A playlist entry to add that is not a library item.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationEntry {
    pub location: String,
    pub title: Option<String>,
}

fn parse_query(json: Option<String>) -> DbResult<Option<ItemQuery>> {
    json.map(|j| {
        serde_json::from_str(&j)
            .map_err(|e| DbError::Invalid(format!("stored filter is invalid: {e}")))
    })
    .transpose()
}

fn to_json(q: &ItemQuery) -> DbResult<String> {
    serde_json::to_string(q).map_err(|e| DbError::Invalid(e.to_string()))
}

fn check_name(name: &str) -> DbResult<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(DbError::Invalid(
            "a name of 1 to 200 characters is needed".into(),
        ));
    }
    Ok(name)
}

/// Smart lists are capped so a broad filter cannot return the whole
/// library in one go: a smart collection lists, and a smart playlist plays,
/// at most this many items. Their counts still say how many match.
pub const SMART_LIMIT: i64 = 1000;

/// Years a rule may name.
const RULE_YEARS: std::ops::RangeInclusive<i64> = 1800..=2200;

/// Read the rules of a smart list as the interface sends them. A rule this
/// version does not know is an error: left out, the list would hold more
/// than was asked for. (Stored rules are read leniently; see `from_json`.)
pub fn parse_rules(rules: &serde_json::Value) -> DbResult<ItemQuery> {
    let known = serde_json::to_value(ItemQuery::default())?;
    let given = rules
        .as_object()
        .ok_or_else(|| DbError::Invalid("the rules of a smart list are not readable".into()))?;
    for (name, value) in given {
        // Paging is not a rule.
        let paging = matches!(name.as_str(), "offset" | "afterId");
        if known.get(name).is_none() || (paging && !value.is_null()) {
            return Err(DbError::Invalid(format!("unknown rule: {name}")));
        }
    }
    let q = serde_json::from_value(rules.clone())
        .map_err(|_| DbError::Invalid("the rules of a smart list are not readable".into()))?;
    check_rules(&q)?;
    Ok(q)
}

/// Refuse rules that cannot mean what the user wants. The interface
/// translates these messages (`src/lib/errors.ts`).
fn check_rules(q: &ItemQuery) -> DbResult<()> {
    let bad = |m: String| Err(DbError::Invalid(m));
    let blank = |s: &Option<String>| s.as_deref().is_none_or(|s| s.trim().is_empty());
    if q.library_id.is_none()
        && q.library_ids.is_empty()
        && q.kinds.is_empty()
        && q.parent_id.is_none()
        && !q.unwatched_only
        && !q.favorites_only
        && blank(&q.genre)
        && q.min_year.is_none()
        && q.max_year.is_none()
        && q.min_height.is_none()
        && blank(&q.search)
        && q.ids.is_empty()
        && q.person_id.is_none()
        && q.limit.is_none()
    {
        return bad("a smart list needs at least one rule".into());
    }
    if let Some(kind) = q.kinds.iter().find(|k| !ITEM_KINDS.contains(&k.as_str())) {
        return bad(format!("unknown kind of item: {kind}"));
    }
    if [q.min_year, q.max_year]
        .iter()
        .flatten()
        .any(|y| !RULE_YEARS.contains(y))
    {
        return bad(format!(
            "years in a rule must be between {} and {}",
            RULE_YEARS.start(),
            RULE_YEARS.end()
        ));
    }
    if let (Some(from), Some(to)) = (q.min_year, q.max_year)
        && from > to
    {
        return bad("the first year is after the last year".into());
    }
    if q.limit.is_some_and(|l| !(1..=SMART_LIMIT).contains(&l)) {
        return bad(format!("the limit must be between 1 and {SMART_LIMIT}"));
    }
    Ok(())
}

/// The kinds of library items, as the schema lists them.
const ITEM_KINDS: [&str; 8] = [
    "movie", "video", "show", "season", "episode", "artist", "album", "track",
];

fn smart_query(q: &ItemQuery) -> ItemQuery {
    let mut q = q.clone();
    q.after_id = None;
    q.limit = Some(q.limit.unwrap_or(SMART_LIMIT).clamp(1, SMART_LIMIT));
    q.offset = None;
    q
}

impl Database {
    /// How many items a smart filter matches, within its own limit (which
    /// may be above [`SMART_LIMIT`]: then fewer are listed than counted).
    async fn smart_count(&self, f: &ItemQuery) -> DbResult<i64> {
        let n = self.count_items(f).await?;
        Ok(match f.limit {
            Some(l) => n.min(l.max(1)),
            None => n,
        })
    }

    // ----- collections -----

    pub async fn create_collection(
        &self,
        name: &str,
        description: Option<&str>,
        filter: Option<&ItemQuery>,
    ) -> DbResult<i64> {
        let name = check_name(name)?;
        filter.map(check_rules).transpose()?;
        let kind = if filter.is_some() { "smart" } else { "manual" };
        let filter = filter.map(to_json).transpose()?;
        let ts = now();
        Ok(sqlx::query_scalar(
            "INSERT INTO collections (name, description, kind, filter_json, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(name)
        .bind(description.map(str::trim).filter(|d| !d.is_empty()))
        .bind(kind)
        .bind(filter)
        .bind(ts)
        .bind(ts)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Rename, re-describe or change the filter of a collection. A filter
    /// can only be changed on smart collections.
    pub async fn update_collection(
        &self,
        id: i64,
        name: Option<&str>,
        description: Option<&str>,
        filter: Option<&ItemQuery>,
    ) -> DbResult<()> {
        let c = self.collection(id).await?;
        if filter.is_some() && c.kind != "smart" {
            return Err(DbError::Invalid(
                "only smart collections have a filter".into(),
            ));
        }
        filter.map(check_rules).transpose()?;
        let name = name
            .map(check_name)
            .transpose()?
            .unwrap_or(&c.name)
            .to_string();
        let description = match description {
            Some(d) => Some(d.trim()).filter(|d| !d.is_empty()).map(String::from),
            None => c.description,
        };
        let filter = match filter {
            Some(f) => Some(to_json(f)?),
            None => c.filter.as_ref().map(to_json).transpose()?,
        };
        sqlx::query("UPDATE collections SET name = ?, description = ?, filter_json = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(description)
            .bind(filter)
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Delete a collection. A provider collection is hidden instead, so a
    /// metadata refresh does not create it again.
    pub async fn delete_collection(&self, id: i64) -> DbResult<()> {
        let r = sqlx::query(
            "UPDATE collections SET hidden = 1, updated_at = ?2 WHERE id = ?1 AND kind = 'provider'",
        )
        .bind(id)
        .bind(now())
        .execute(&self.pool)
        .await?;
        if r.rows_affected() > 0 {
            return Ok(());
        }
        let r = sqlx::query("DELETE FROM collections WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(DbError::not_found("collection", id));
        }
        Ok(())
    }

    async fn collection_row(&self, id: i64) -> DbResult<CollectionRow> {
        sqlx::query_as("SELECT id, name, description, kind, filter_json, updated_at, provider FROM collections WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| DbError::not_found("collection", id))
    }

    pub async fn collection(&self, id: i64) -> DbResult<CollectionSummary> {
        let row = self.collection_row(id).await?;
        self.summarise_collection(row).await
    }

    async fn summarise_collection(
        &self,
        (id, name, description, kind, filter_json, updated_at, provider): CollectionRow,
    ) -> DbResult<CollectionSummary> {
        let filter = parse_query(filter_json)?;
        let (item_count, items) = match &filter {
            Some(f) => {
                // Only the tile's posters are needed, not every match.
                let mut q = smart_query(f);
                q.limit = q.limit.map(|l| l.min(4));
                (self.smart_count(f).await?, self.list_items(&q).await?)
            }
            None => {
                let items = self.manual_collection_items(id).await?;
                (items.len() as i64, items)
            }
        };
        Ok(CollectionSummary {
            id,
            name,
            description,
            kind,
            provider,
            filter,
            item_count,
            posters: items
                .iter()
                .filter_map(|i| i.poster.clone())
                .take(4)
                .collect(),
            updated_at,
        })
    }

    /// Every collection, except hidden ones and provider collections with
    /// fewer than two items in the library (a series of one is no series).
    pub async fn list_collections(&self) -> DbResult<Vec<CollectionSummary>> {
        let rows: Vec<CollectionRow> = sqlx::query_as(
            "SELECT id, name, description, kind, filter_json, updated_at, provider FROM collections
             WHERE hidden = 0 ORDER BY name COLLATE NOCASE",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let c = self.summarise_collection(row).await?;
            if c.kind != "provider" || c.item_count >= 2 {
                out.push(c);
            }
        }
        Ok(out)
    }

    async fn manual_collection_items(&self, id: i64) -> DbResult<Vec<ItemSummary>> {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT item_id FROM collection_items WHERE collection_id = ? ORDER BY position, item_id")
            .bind(id)
            .fetch_all(&self.pool)
            .await?;
        self.items_in_order(&ids).await
    }

    /// Library items for `ids`, in that order (unknown ids are skipped).
    pub(crate) async fn items_in_order(&self, ids: &[i64]) -> DbResult<Vec<ItemSummary>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut found = Vec::new();
        for chunk in ids.chunks(500) {
            let q = ItemQuery {
                ids: chunk.to_vec(),
                limit: Some(chunk.len() as i64),
                ..Default::default()
            };
            found.extend(self.list_items(&q).await?);
        }
        let mut by_id: std::collections::HashMap<i64, ItemSummary> =
            found.into_iter().map(|i| (i.id, i)).collect();
        Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    /// The items of a collection: hand-picked ones in their order, or the
    /// current result of a smart collection's filter.
    pub async fn collection_items(&self, id: i64) -> DbResult<Vec<ItemSummary>> {
        let (_, _, _, _, filter_json, _, _) = self.collection_row(id).await?;
        match parse_query(filter_json)? {
            Some(f) => self.list_items(&smart_query(&f)).await,
            None => self.manual_collection_items(id).await,
        }
    }

    /// Add items to a manual collection (items already in it stay where
    /// they are). Returns how many were added.
    pub async fn add_to_collection(&self, id: i64, item_ids: &[i64]) -> DbResult<usize> {
        let c = self.collection(id).await?;
        if c.kind != "manual" {
            return Err(DbError::Invalid(
                "smart collections are defined by their filter".into(),
            ));
        }
        let mut tx = self.write_tx().await?;
        let mut next: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM collection_items WHERE collection_id = ?",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut added = 0;
        for item in item_ids {
            let r = sqlx::query(
                "INSERT OR IGNORE INTO collection_items (collection_id, item_id, position)
                 SELECT ?, id, ? FROM media_items WHERE id = ?",
            )
            .bind(id)
            .bind(next)
            .bind(item)
            .execute(&mut *tx)
            .await?;
            if r.rows_affected() > 0 {
                added += 1;
                next += 1;
            }
        }
        touch(&mut tx, "collections", id).await?;
        tx.commit().await?;
        Ok(added)
    }

    pub async fn remove_from_collection(&self, id: i64, item_id: i64) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query("DELETE FROM collection_items WHERE collection_id = ? AND item_id = ?")
            .bind(id)
            .bind(item_id)
            .execute(&mut *tx)
            .await?;
        touch(&mut tx, "collections", id).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Manual collections an item belongs to: (id, name).
    pub async fn collections_of_item(&self, item_id: i64) -> DbResult<Vec<(i64, String)>> {
        Ok(sqlx::query_as(
            "SELECT c.id, c.name FROM collections c JOIN collection_items ci ON ci.collection_id = c.id
             WHERE ci.item_id = ? AND c.hidden = 0 ORDER BY c.name COLLATE NOCASE",
        )
        .bind(item_id)
        .fetch_all(&self.pool)
        .await?)
    }

    // ----- playlists -----

    pub async fn create_playlist(&self, name: &str, rules: Option<&ItemQuery>) -> DbResult<i64> {
        let name = check_name(name)?;
        rules.map(check_rules).transpose()?;
        let kind = if rules.is_some() { "smart" } else { "standard" };
        let rules = rules.map(to_json).transpose()?;
        let ts = now();
        Ok(sqlx::query_scalar(
            "INSERT INTO playlists (user_id, name, kind, rules_json, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(self.user_id)
        .bind(name)
        .bind(kind)
        .bind(rules)
        .bind(ts)
        .bind(ts)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn update_playlist(
        &self,
        id: i64,
        name: Option<&str>,
        rules: Option<&ItemQuery>,
    ) -> DbResult<()> {
        let p = self.playlist(id).await?;
        if rules.is_some() && p.kind != "smart" {
            return Err(DbError::Invalid("only smart playlists have rules".into()));
        }
        rules.map(check_rules).transpose()?;
        let name = name
            .map(check_name)
            .transpose()?
            .unwrap_or(&p.name)
            .to_string();
        let rules = match rules {
            Some(r) => Some(to_json(r)?),
            None => p.rules.as_ref().map(to_json).transpose()?,
        };
        sqlx::query("UPDATE playlists SET name = ?, rules_json = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(rules)
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_playlist(&self, id: i64) -> DbResult<()> {
        let r = sqlx::query("DELETE FROM playlists WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(self.user_id)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(DbError::not_found("playlist", id));
        }
        Ok(())
    }

    async fn playlist_row(&self, id: i64) -> DbResult<(i64, String, String, Option<String>, i64)> {
        sqlx::query_as("SELECT id, name, kind, rules_json, updated_at FROM playlists WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(self.user_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| DbError::not_found("playlist", id))
    }

    async fn summarise_playlist(
        &self,
        (id, name, kind, rules_json, updated_at): (i64, String, String, Option<String>, i64),
    ) -> DbResult<PlaylistSummary> {
        let rules = parse_query(rules_json)?;
        let (entry_count, duration_ms) = match &rules {
            Some(r) => {
                // The duration is of what plays: at most SMART_LIMIT items.
                let items = self.list_items(&smart_query(r)).await?;
                (
                    self.smart_count(r).await?,
                    items.iter().filter_map(|i| i.runtime_ms).sum(),
                )
            }
            None => {
                sqlx::query_as(
                    "SELECT COUNT(*), COALESCE(SUM(i.runtime_ms), 0) FROM playlist_entries e
                 LEFT JOIN media_items i ON i.id = e.item_id WHERE e.playlist_id = ?",
                )
                .bind(id)
                .fetch_one(&self.pool)
                .await?
            }
        };
        Ok(PlaylistSummary {
            id,
            name,
            kind,
            rules,
            entry_count,
            duration_ms,
            updated_at,
        })
    }

    pub async fn playlist(&self, id: i64) -> DbResult<PlaylistSummary> {
        let row = self.playlist_row(id).await?;
        self.summarise_playlist(row).await
    }

    pub async fn list_playlists(&self) -> DbResult<Vec<PlaylistSummary>> {
        let rows: Vec<(i64, String, String, Option<String>, i64)> = sqlx::query_as(
            "SELECT id, name, kind, rules_json, updated_at FROM playlists WHERE user_id = ? ORDER BY name COLLATE NOCASE",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.summarise_playlist(row).await?);
        }
        Ok(out)
    }

    pub async fn playlist_entries(&self, id: i64) -> DbResult<Vec<PlaylistEntry>> {
        let (_, _, _, rules_json, _) = self.playlist_row(id).await?;
        if let Some(rules) = parse_query(rules_json)? {
            let items = self.list_items(&smart_query(&rules)).await?;
            return Ok(items
                .into_iter()
                .enumerate()
                .map(|(n, i)| PlaylistEntry {
                    id: None,
                    position: n as i64,
                    title: i.title.clone(),
                    item: Some(i),
                    location: None,
                })
                .collect());
        }
        let rows: Vec<EntryRow> = sqlx::query_as(
            "SELECT id, position, item_id, location, title FROM playlist_entries WHERE playlist_id = ? ORDER BY position, id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let ids: Vec<i64> = rows.iter().filter_map(|r| r.2).collect();
        let items: std::collections::HashMap<i64, ItemSummary> = self
            .items_in_order(&ids)
            .await?
            .into_iter()
            .map(|i| (i.id, i))
            .collect();
        Ok(rows
            .into_iter()
            .map(|(eid, position, item_id, location, title)| {
                let item = item_id.and_then(|i| items.get(&i).cloned());
                let title = item
                    .as_ref()
                    .map(|i| i.title.clone())
                    .or(title)
                    .or_else(|| location.as_deref().map(file_name))
                    .unwrap_or_default();
                PlaylistEntry {
                    id: Some(eid),
                    position,
                    item,
                    location,
                    title,
                }
            })
            .collect())
    }

    /// Append library items to a standard playlist. A show, season, album
    /// or artist adds what it contains, in play order. Returns the number
    /// of entries added.
    pub async fn add_to_playlist(&self, id: i64, item_ids: &[i64]) -> DbResult<usize> {
        self.require_standard(id).await?;
        let mut expanded = Vec::new();
        for &item in item_ids {
            let (rows, _) = self.queue_for_item(item).await?;
            let own: Vec<i64> = rows
                .iter()
                .filter(|r| r.item_id == item)
                .map(|r| r.item_id)
                .collect();
            expanded.extend(if own.is_empty() {
                rows.iter().map(|r| r.item_id).collect()
            } else {
                own
            });
        }
        let mut tx = self.write_tx().await?;
        let mut next = next_position(&mut tx, id).await?;
        for item in &expanded {
            sqlx::query(
                "INSERT INTO playlist_entries (playlist_id, position, item_id) VALUES (?, ?, ?)",
            )
            .bind(id)
            .bind(next)
            .bind(item)
            .execute(&mut *tx)
            .await?;
            next += 1;
        }
        touch(&mut tx, "playlists", id).await?;
        tx.commit().await?;
        Ok(expanded.len())
    }

    /// The library's files on network shares, by address.
    pub async fn remote_locations(&self) -> DbResult<std::collections::HashSet<String>> {
        let all: Vec<String> =
            sqlx::query_scalar("SELECT path FROM media_files WHERE path LIKE '%://%'")
                .fetch_all(&self.pool)
                .await?;
        Ok(all.into_iter().collect())
    }

    /// Append files or URLs. Paths that belong to a library item are
    /// stored as that item, so they keep their metadata and history.
    pub async fn add_locations_to_playlist(
        &self,
        id: i64,
        entries: &[LocationEntry],
    ) -> DbResult<usize> {
        self.require_standard(id).await?;
        let mut tx = self.write_tx().await?;
        let mut next = next_position(&mut tx, id).await?;
        let mut added = 0;
        for e in entries {
            // A file name may begin or end with a space; an address does not.
            let location = match e.location.trim() {
                "" => continue,
                trimmed if kinora_core::remote::is_remote(trimmed) => trimmed,
                _ => &e.location,
            };
            let item: Option<i64> = sqlx::query_scalar(
                "SELECT m.item_id FROM media_files f JOIN media_item_files m ON m.file_id = f.id WHERE f.path = ? LIMIT 1",
            )
            .bind(location)
            .fetch_optional(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO playlist_entries (playlist_id, position, item_id, location, title) VALUES (?, ?, ?, ?, ?)")
                .bind(id)
                .bind(next)
                .bind(item)
                .bind(item.is_none().then_some(location))
                .bind(e.title.as_deref().filter(|t| !t.trim().is_empty()))
                .execute(&mut *tx)
                .await?;
            next += 1;
            added += 1;
        }
        touch(&mut tx, "playlists", id).await?;
        tx.commit().await?;
        Ok(added)
    }

    pub async fn remove_playlist_entry(&self, id: i64, entry_id: i64) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        let r = sqlx::query("DELETE FROM playlist_entries WHERE id = ? AND playlist_id = ?")
            .bind(entry_id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if r.rows_affected() == 0 {
            return Err(DbError::not_found("playlist entry", entry_id));
        }
        renumber(&mut tx, id, None).await?;
        touch(&mut tx, "playlists", id).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Move an entry to `to` (0-based, clamped).
    pub async fn move_playlist_entry(&self, id: i64, entry_id: i64, to: usize) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        renumber(&mut tx, id, Some((entry_id, to))).await?;
        touch(&mut tx, "playlists", id).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn require_standard(&self, id: i64) -> DbResult<()> {
        if self.playlist_row(id).await?.2 != "standard" {
            return Err(DbError::Invalid(
                "smart playlists are defined by their rules".into(),
            ));
        }
        Ok(())
    }
}

fn file_name(location: &str) -> String {
    location
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(location)
        .to_string()
}

async fn next_position(conn: &mut SqliteConnection, playlist: i64) -> DbResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_entries WHERE playlist_id = ?",
    )
    .bind(playlist)
    .fetch_one(conn)
    .await?)
}

/// Rewrite positions as 0..n, optionally moving one entry first.
async fn renumber(
    conn: &mut SqliteConnection,
    playlist: i64,
    mv: Option<(i64, usize)>,
) -> DbResult<()> {
    let mut ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM playlist_entries WHERE playlist_id = ? ORDER BY position, id",
    )
    .bind(playlist)
    .fetch_all(&mut *conn)
    .await?;
    if let Some((entry, to)) = mv {
        let from = ids
            .iter()
            .position(|i| *i == entry)
            .ok_or_else(|| DbError::not_found("playlist entry", entry))?;
        let e = ids.remove(from);
        ids.insert(to.min(ids.len()), e);
    }
    for (n, eid) in ids.iter().enumerate() {
        sqlx::query("UPDATE playlist_entries SET position = ? WHERE id = ?")
            .bind(n as i64)
            .bind(eid)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

async fn touch(conn: &mut SqliteConnection, table: &str, id: i64) -> DbResult<()> {
    let sql = match table {
        "collections" => "UPDATE collections SET updated_at = ? WHERE id = ?",
        _ => "UPDATE playlists SET updated_at = ? WHERE id = ?",
    };
    sqlx::query(sql).bind(now()).bind(id).execute(conn).await?;
    Ok(())
}
