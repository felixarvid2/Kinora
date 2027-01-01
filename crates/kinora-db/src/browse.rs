//! Read models for browsing the library.

use serde::{Deserialize, Serialize};
use sqlx::{QueryBuilder, Row, Sqlite};

use crate::media::{StreamRecord, SubtitleRecord, sort_title};
use crate::{Database, DbError, DbResult, now};

/// One tile in a grid or row of a list.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ItemSummary {
    pub id: i64,
    pub library_id: i64,
    pub kind: String,
    pub title: String,
    pub year: Option<i64>,
    /// First air date, when supplied. Expose it on lists so a calendar
    /// doesn't have to load files, credits and tracks for every episode.
    pub release_date: Option<String>,
    pub parent_id: Option<i64>,
    /// Show title for seasons and episodes, artist for albums and tracks.
    pub parent_title: Option<String>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub episode_number_end: Option<i64>,
    pub track_number: Option<i64>,
    pub disc_number: Option<i64>,
    pub runtime_ms: Option<i64>,
    pub rating: Option<f64>,
    pub overview: Option<String>,
    /// Image path relative to the data directory.
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub added_at: i64,
    pub watched: bool,
    pub favorite: bool,
    pub play_count: i64,
    pub position_ms: Option<i64>,
    pub child_count: i64,
    /// Unwatched playable items below a show, season, artist or album.
    pub unwatched_count: i64,
    pub height: Option<i64>,
    /// Every file of this item is currently missing.
    pub missing: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemSort {
    #[default]
    Title,
    Added,
    Year,
    Rating,
    /// Season/episode/disc/track order.
    Number,
    LastPlayed,
}

/// Filters for [`Database::list_items`]. All fields are optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemQuery {
    pub library_id: Option<i64>,
    /// Only items in these libraries (with `library_id`, both apply).
    pub library_ids: Vec<i64>,
    pub kinds: Vec<String>,
    pub parent_id: Option<i64>,
    pub sort: ItemSort,
    pub descending: bool,
    pub unwatched_only: bool,
    pub favorites_only: bool,
    pub genre: Option<String>,
    pub min_year: Option<i64>,
    pub max_year: Option<i64>,
    pub min_height: Option<i64>,
    pub search: Option<String>,
    /// Include playable episodes of matching series in the discovery view.
    pub include_series: bool,
    /// Only these items (collections, playlists).
    pub ids: Vec<i64>,
    /// Only items this person is credited on.
    pub person_id: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// The id of the last item of the page just read: the next page starts
    /// after it in the sort's order, instead of skipping `offset` rows,
    /// which is then ignored.
    pub after_id: Option<i64>,
}

const SUMMARY_SELECT_TEMPLATE: &str = "
SELECT i.id, i.library_id, i.kind, i.title, i.year, i.release_date, i.parent_id,
  CASE i.kind
    WHEN 'episode' THEN (SELECT s.title FROM media_items se JOIN media_items s ON s.id = se.parent_id WHERE se.id = i.parent_id)
    WHEN 'track' THEN (SELECT ar.title FROM media_items al JOIN media_items ar ON ar.id = al.parent_id WHERE al.id = i.parent_id)
    ELSE p.title END AS parent_title,
  i.season_number, i.episode_number, i.episode_number_end, i.track_number, i.disc_number,
  i.runtime_ms, i.rating, i.overview,
  COALESCE(
    (SELECT a.local_path FROM artwork a WHERE a.item_id = i.id AND a.is_selected = 1 AND a.kind IN ('poster','cover') LIMIT 1),
    (SELECT a.local_path FROM artwork a WHERE a.item_id = i.id AND a.is_selected = 1 AND a.kind = 'thumb' LIMIT 1),
    (SELECT a.local_path FROM artwork a WHERE a.item_id = i.parent_id AND a.is_selected = 1 AND a.kind IN ('poster','cover') LIMIT 1),
    (SELECT a.local_path FROM artwork a JOIN media_items c ON c.id = a.item_id
       WHERE c.parent_id = i.id AND a.is_selected = 1 ORDER BY c.season_number, c.episode_number, c.track_number LIMIT 1),
    (SELECT a.local_path FROM artwork a JOIN media_items c ON c.id = a.item_id JOIN media_items s ON s.id = c.parent_id
       WHERE s.parent_id = i.id AND a.is_selected = 1 ORDER BY s.season_number, c.episode_number LIMIT 1)
  ) AS poster,
  (SELECT a.local_path FROM artwork a WHERE a.item_id IN (i.id, i.parent_id) AND a.is_selected = 1 AND a.kind = 'backdrop' LIMIT 1) AS backdrop,
  i.added_at,
  COALESCE(u.watched, 0) AS watched,
  COALESCE(u.favorite, 0) AS favorite,
  COALESCE(u.play_count, 0) AS play_count,
  (SELECT MAX(pp.position_ms) FROM playback_positions pp JOIN media_item_files m ON m.file_id = pp.file_id
     WHERE m.item_id = i.id AND pp.user_id = ?1) AS position_ms,
  (SELECT COUNT(*) FROM media_items c WHERE c.parent_id = i.id) AS child_count,
  (WITH RECURSIVE tree(id, kind) AS (
      SELECT c.id, c.kind FROM media_items c WHERE c.parent_id = i.id
      UNION ALL SELECT c.id, c.kind FROM media_items c JOIN tree t ON c.parent_id = t.id)
   SELECT COUNT(*) FROM tree t WHERE t.kind IN ('episode','track')
     AND NOT EXISTS (SELECT 1 FROM user_item_data x WHERE x.item_id = t.id AND x.user_id = ?1 AND x.watched = 1)) AS unwatched_count,
  (SELECT MAX(f.height) FROM media_item_files m JOIN media_files f ON f.id = m.file_id WHERE m.item_id = i.id) AS height,
  (EXISTS (SELECT 1 FROM media_item_files m WHERE m.item_id = i.id)
     AND NOT EXISTS (SELECT 1 FROM media_item_files m JOIN media_files f ON f.id = m.file_id
                     WHERE m.item_id = i.id AND f.missing_since IS NULL)) AS missing
FROM media_items i
LEFT JOIN media_items p ON p.id = i.parent_id
LEFT JOIN user_item_data u ON u.item_id = i.id AND u.user_id = ?1
";

/// The summary query for one user. The id is an integer, so formatting it
/// into the SQL cannot inject anything.
fn summary_select(user_id: i64) -> String {
    SUMMARY_SELECT_TEMPLATE.replace("?1", &user_id.to_string())
}

/// Fold the letters that are letters of their own (`æ` is `ae`, `ß` is `ss`)
/// and that the FTS5 tokenizer's `remove_diacritics` does not fold, in both
/// cases. The index is built over the same table
/// (`0014_search_folds.sql`), so a query and the index compare the same
/// text: `Søren` and `soren` both find *Søren*.
pub(crate) fn fold(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'æ' => folded.push_str("ae"),
            'œ' => folded.push_str("oe"),
            'ø' => folded.push('o'),
            'ß' => folded.push_str("ss"),
            'þ' => folded.push_str("th"),
            'ð' | 'đ' => folded.push('d'),
            'ł' => folded.push('l'),
            'ħ' => folded.push('h'),
            'ı' => folded.push('i'),
            'Æ' => folded.push_str("Ae"),
            'Œ' => folded.push_str("Oe"),
            'Ø' => folded.push('O'),
            'ẞ' => folded.push_str("SS"),
            'Þ' => folded.push_str("Th"),
            'Ð' | 'Đ' => folded.push('D'),
            'Ł' => folded.push('L'),
            'Ħ' => folded.push('H'),
            other => folded.push(other),
        }
    }
    folded
}

/// Turn free text into an FTS5 prefix query: `star wa` → `"star"* "wa"*`,
/// with every term folded as the index is.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"*", fold(t)))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// The `WHERE` clause of an item query.
fn push_filters(b: &mut QueryBuilder<Sqlite>, q: &ItemQuery) {
    b.push(" WHERE 1 = 1");
    if let Some(lib) = q.library_id {
        b.push(" AND i.library_id = ").push_bind(lib);
    }
    if !q.kinds.is_empty() {
        b.push(" AND i.kind IN (");
        let mut sep = b.separated(", ");
        for k in &q.kinds {
            sep.push_bind(k.clone());
        }
        b.push(")");
    }
    if let Some(parent) = q.parent_id {
        b.push(" AND i.parent_id = ").push_bind(parent);
    }
    if !q.ids.is_empty() {
        b.push(" AND i.id IN (");
        let mut sep = b.separated(", ");
        for id in &q.ids {
            sep.push_bind(*id);
        }
        b.push(")");
    }
    if q.unwatched_only {
        b.push(" AND COALESCE(u.watched, 0) = 0");
    }
    if q.favorites_only {
        b.push(" AND COALESCE(u.favorite, 0) = 1");
    }
    if let Some(p) = q.person_id {
        b.push(" AND EXISTS (SELECT 1 FROM credits c WHERE c.item_id = i.id AND c.person_id = ")
            .push_bind(p)
            .push(")");
    }
    if let Some(g) = &q.genre {
        b.push(" AND EXISTS (SELECT 1 FROM item_genres ig JOIN genres g ON g.id = ig.genre_id WHERE ig.item_id = i.id AND g.name = ")
            .push_bind(g.clone())
            .push(")");
    }
    if let Some(y) = q.min_year {
        b.push(" AND i.year >= ").push_bind(y);
    }
    if let Some(y) = q.max_year {
        b.push(" AND i.year <= ").push_bind(y);
    }
    if let Some(h) = q.min_height {
        b.push(" AND (SELECT MAX(f.height) FROM media_item_files m JOIN media_files f ON f.id = m.file_id WHERE m.item_id = i.id) >= ")
            .push_bind(h);
    }
    if let Some(fts) = q.search.as_deref().and_then(fts_query) {
        b.push(" AND i.id IN (SELECT rowid FROM media_items_fts WHERE media_items_fts MATCH ")
            .push_bind(fts.clone());
        if q.include_series {
            // Expand only matching shows. The outer query still applies library
            // visibility, media kind and pagination to each episode.
            b.push(" UNION ALL SELECT ep.id FROM media_items ep
                     JOIN media_items season ON ep.parent_id=season.id
                     WHERE ep.kind='episode' AND season.kind='season'
                     AND season.parent_id IN (SELECT rowid FROM media_items_fts WHERE media_items_fts MATCH ")
                .push_bind(fts)
                .push(")");
        }
        b.push(")");
    }
    if !q.library_ids.is_empty() {
        b.push(" AND i.library_id IN (");
        let mut sep = b.separated(", ");
        for id in &q.library_ids {
            sep.push_bind(*id);
        }
        b.push(")");
    }
}

/// The type of a sort's term, so a cursor can bind it back the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyKind {
    Int,
    Real,
    Text,
}

/// A missing term is ordered as the smallest value: SQLite puts `NULL`
/// first when ascending and last when descending, which is where an integer
/// below every year, number or play time goes. With no term left `NULL`, a
/// page can compare the whole sort as one row value, and the row value is
/// exactly the order SQLite already uses.
const MIN_INT: &str = "-9223372036854775808";
const MIN_REAL: &str = "-1e300";

/// The terms of a page's order, without the id [`order_by`] adds last: the
/// SQL expression and the type of its value. The expressions are the ones
/// the order indexes in `0015_keyset_order_indexes.sql` are built over.
fn order_terms(q: &ItemQuery) -> Vec<(String, KeyKind)> {
    let int = |column: &str| format!("COALESCE({column}, {MIN_INT})");
    match q.sort {
        ItemSort::Title => vec![
            ("i.sort_title".into(), KeyKind::Text),
            (int("i.year"), KeyKind::Int),
        ],
        ItemSort::Added => vec![("i.added_at".into(), KeyKind::Int)],
        ItemSort::Year => vec![
            (int("i.year"), KeyKind::Int),
            ("i.sort_title".into(), KeyKind::Text),
        ],
        ItemSort::Rating => vec![
            (format!("COALESCE(i.rating, {MIN_REAL})"), KeyKind::Real),
            ("i.sort_title".into(), KeyKind::Text),
        ],
        ItemSort::Number => vec![
            (int("i.season_number"), KeyKind::Int),
            ("COALESCE(i.disc_number, 1)".into(), KeyKind::Int),
            (int("i.episode_number"), KeyKind::Int),
            (int("i.track_number"), KeyKind::Int),
            ("i.sort_title".into(), KeyKind::Text),
        ],
        ItemSort::LastPlayed => vec![
            (int("u.last_played_at"), KeyKind::Int),
            ("i.sort_title".into(), KeyKind::Text),
        ],
    }
}

/// The `ORDER BY` of a page. Every tie-breaker follows the sort's own
/// direction, so one index (read forwards or backwards) serves both
/// directions: `i.sort_title DESC, i.year ASC` would need a second index.
/// The item id comes last, so pages never repeat or skip an item.
fn order_by(q: &ItemQuery) -> String {
    let dir = if q.descending { "DESC" } else { "ASC" };
    let mut terms: Vec<String> = order_terms(q)
        .iter()
        .map(|(expr, _)| format!("{expr} {dir}"))
        .collect();
    terms.push(format!("i.id {dir}"));
    terms.join(", ")
}

/// The value of one sort term, read from the row a page ends at.
#[derive(Debug, Clone, PartialEq)]
enum SortKey {
    Int(i64),
    Real(f64),
    Text(String),
}

/// Where the next page of a grid continues: the sort's terms and the id of
/// the item the previous page ended at. A page asked for this way seeks
/// straight to that point, however deep it is, where an `OFFSET` walks
/// every row before it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cursor {
    keys: Vec<SortKey>,
    id: i64,
}

/// The `AND` that keeps only the rows after `cursor` in the sort's order.
fn push_after(b: &mut QueryBuilder<Sqlite>, q: &ItemQuery, cursor: &Cursor) {
    let terms = order_terms(q);
    debug_assert_eq!(terms.len(), cursor.keys.len());
    // Ascending, after the cursor is the larger row value; descending, the
    // smaller one, as every term of the order flipped with it.
    let op = if q.descending { "<" } else { ">" };
    b.push(" AND (");
    for (expr, _) in &terms {
        b.push(expr.clone()).push(", ");
    }
    b.push("i.id) ").push(op).push(" (");
    let mut values = b.separated(", ");
    for key in &cursor.keys {
        match key {
            SortKey::Int(v) => {
                values.push_bind(*v);
            }
            SortKey::Real(v) => {
                values.push_bind(*v);
            }
            SortKey::Text(v) => {
                values.push_bind(v.clone());
            }
        }
    }
    values.push_bind(cursor.id);
    b.push(")");
}

/// The filters, sort, limit and offset (or cursor) of a page: the part
/// shared by [`Database::list_items`] and [`Database::page_ids_query`].
fn push_page(b: &mut QueryBuilder<Sqlite>, q: &ItemQuery, cursor: Option<&Cursor>) {
    push_filters(b, q);
    if let Some(cursor) = cursor {
        push_after(b, q, cursor);
    }
    b.push(" ORDER BY ").push(order_by(q));
    b.push(" LIMIT ")
        .push_bind(q.limit.unwrap_or(500).clamp(1, 5000));
    // A page that continues after a key does not skip anything, so an
    // offset is only used by a page asked for by number.
    if cursor.is_none() {
        b.push(" OFFSET ").push_bind(q.offset.unwrap_or(0).max(0));
    }
}

impl Database {
    /// The ids of a page, in order, without their summaries: the inner
    /// query of `list_items`, so a test can check the plan.
    #[cfg(test)]
    pub(crate) fn page_ids_query(&self, q: &ItemQuery) -> QueryBuilder<Sqlite> {
        self.page_ids_query_after(q, None)
    }

    #[cfg(test)]
    pub(crate) fn page_ids_query_after(
        &self,
        q: &ItemQuery,
        cursor: Option<&Cursor>,
    ) -> QueryBuilder<Sqlite> {
        let mut b = QueryBuilder::new(format!(
            "SELECT i.id FROM media_items i
             LEFT JOIN user_item_data u ON u.item_id = i.id AND u.user_id = {}",
            self.user_id
        ));
        push_page(&mut b, q, cursor);
        b
    }

    /// Where the page after the item with this id continues, in `q`'s sort
    /// order, or `None` when the item is gone: its place in that order is
    /// unknown then, so the page after it is empty rather than a repeat.
    #[cfg(test)]
    pub(crate) async fn page_cursor(&self, q: &ItemQuery, id: i64) -> DbResult<Option<Cursor>> {
        self.cursor_at(q, id).await
    }

    /// The sort's terms and the id of one item, read for the next page.
    async fn cursor_at(&self, q: &ItemQuery, id: i64) -> DbResult<Option<Cursor>> {
        let terms = order_terms(q);
        let columns: Vec<String> = terms
            .iter()
            .map(|(expr, kind)| {
                let cast = match kind {
                    KeyKind::Int => "INTEGER",
                    KeyKind::Real => "REAL",
                    KeyKind::Text => "TEXT",
                };
                format!("CAST({expr} AS {cast})")
            })
            .collect();
        let sql = format!(
            "SELECT {}, i.id FROM media_items i
             LEFT JOIN user_item_data u ON u.item_id = i.id AND u.user_id = {}
             WHERE i.id = ?",
            columns.join(", "),
            self.user_id
        );
        let Some(row) = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        let mut keys = Vec::with_capacity(terms.len());
        for (index, (_, kind)) in terms.iter().enumerate() {
            keys.push(match kind {
                KeyKind::Int => SortKey::Int(row.try_get(index)?),
                KeyKind::Real => SortKey::Real(row.try_get(index)?),
                KeyKind::Text => SortKey::Text(row.try_get(index)?),
            });
        }
        Ok(Some(Cursor {
            keys,
            id: row.try_get(terms.len())?,
        }))
    }

    /// One page of a grid. A page asked for with [`ItemQuery::after_id`]
    /// continues straight after that item instead of skipping `offset` rows,
    /// so a deep page costs about what the first one does.
    pub async fn list_items(&self, q: &ItemQuery) -> DbResult<Vec<ItemSummary>> {
        let cursor = match q.after_id {
            Some(id) => match self.cursor_at(q, id).await? {
                Some(cursor) => Some(cursor),
                None => return Ok(Vec::new()),
            },
            None => None,
        };
        // The page's ids are chosen first, from the bare table, and only
        // they get the summary's subqueries (posters, counts, progress).
        // Otherwise SQLite works those out for every row it sorts or skips.
        let mut b: QueryBuilder<Sqlite> = QueryBuilder::new(summary_select(self.user_id));
        b.push(format!(
            " WHERE i.id IN (SELECT i.id FROM media_items i
              LEFT JOIN user_item_data u ON u.item_id = i.id AND u.user_id = {}",
            self.user_id
        ));
        push_page(&mut b, q, cursor.as_ref());
        b.push(") ORDER BY ").push(order_by(q));
        Ok(b.build_query_as().fetch_all(&self.pool).await?)
    }

    /// How many items [`Database::list_items`] would list without its
    /// limit and offset, so a page of them can say how many there are.
    pub(crate) fn count_query(&self, q: &ItemQuery) -> QueryBuilder<Sqlite> {
        let mut b = QueryBuilder::new(format!(
            "SELECT COUNT(*) FROM media_items i
             LEFT JOIN user_item_data u ON u.item_id = i.id AND u.user_id = {}",
            self.user_id
        ));
        push_filters(&mut b, q);
        b
    }

    pub async fn count_items(&self, q: &ItemQuery) -> DbResult<i64> {
        let mut b = self.count_query(q);
        Ok(b.build_query_scalar().fetch_one(&self.pool).await?)
    }

    pub async fn item_summary(&self, id: i64) -> DbResult<ItemSummary> {
        let mut b: QueryBuilder<Sqlite> = QueryBuilder::new(summary_select(self.user_id));
        b.push(" WHERE i.id = ").push_bind(id);
        b.build_query_as()
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| DbError::not_found("item", id))
    }

    /// One indexed lookup per visible show, including shows with no history.
    pub async fn next_for_show(&self, show: i64) -> DbResult<Option<ItemSummary>> {
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT e.id FROM media_items s JOIN media_items e ON e.parent_id=s.id
             WHERE s.parent_id=? AND s.kind='season' AND e.kind='episode'
             AND NOT EXISTS (SELECT 1 FROM user_item_data u WHERE u.item_id=e.id AND u.user_id=? AND u.watched=1)
             AND EXISTS (SELECT 1 FROM media_item_files m JOIN media_files f ON f.id=m.file_id
                         WHERE m.item_id=e.id AND f.missing_since IS NULL)
             ORDER BY s.season_number=0, s.season_number, e.episode_number, e.id LIMIT 1")
            .bind(show).bind(self.user_id).fetch_optional(&self.pool).await?;
        match id {
            Some(id) => self.item_summary(id).await.map(Some),
            None => Ok(None),
        }
    }

    /// Episodes to watch next: per show with progress, the first unwatched
    /// episode after the last watched one ("Next up").
    pub async fn next_up(&self, limit: i64) -> DbResult<Vec<ItemSummary>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "WITH eps AS (
                SELECT e.id, s.parent_id AS show_id, s.season_number AS sn, e.episode_number AS en,
                       COALESCE(u.watched, 0) AS watched, u.last_played_at AS played
                FROM media_items e JOIN media_items s ON s.id = e.parent_id
                LEFT JOIN user_item_data u ON u.item_id = e.id AND u.user_id = ?1
                WHERE e.kind = 'episode'),
             last AS (
                SELECT show_id, MAX(played) AS played,
                       (SELECT sn * 100000 + en FROM eps e2 WHERE e2.show_id = eps.show_id AND e2.watched = 1
                        ORDER BY e2.played DESC, sn DESC, en DESC LIMIT 1) AS pos
                FROM eps WHERE watched = 1 GROUP BY show_id)
             SELECT (SELECT e.id FROM eps e WHERE e.show_id = last.show_id AND e.watched = 0
                     AND e.sn * 100000 + e.en > last.pos ORDER BY e.sn, e.en LIMIT 1) AS next
             FROM last WHERE next IS NOT NULL ORDER BY last.played DESC LIMIT ?2",
        )
        .bind(self.user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.push(self.item_summary(id).await?);
        }
        Ok(out)
    }

    /// Library items that are partly watched, most recent first.
    pub async fn items_in_progress(&self, limit: i64) -> DbResult<Vec<ItemSummary>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT m.item_id FROM playback_positions pp JOIN media_item_files m ON m.file_id = pp.file_id
             WHERE pp.user_id = ? AND pp.position_ms > 0 GROUP BY m.item_id ORDER BY MAX(pp.updated_at) DESC LIMIT ?",
        )
        .bind(self.user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.push(self.item_summary(id).await?);
        }
        Ok(out)
    }

    pub async fn item_detail(&self, id: i64) -> DbResult<ItemDetail> {
        let summary = self.item_summary(id).await?;
        let extra: ItemExtra = sqlx::query_as(
            "SELECT original_title, tagline, content_rating, match_status, locked_fields
             FROM media_items WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        let genres = sqlx::query_scalar(
            "SELECT g.name FROM item_genres ig JOIN genres g ON g.id = ig.genre_id WHERE ig.item_id = ? ORDER BY g.name",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let credits = sqlx::query_as(
            "SELECT p.id AS person_id, p.name, c.role, c.character, p.photo_path FROM credits c JOIN people p ON p.id = c.person_id
             WHERE c.item_id = ? ORDER BY CASE c.role WHEN 'director' THEN 0 WHEN 'creator' THEN 1 WHEN 'actor' THEN 2 ELSE 3 END, c.position",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let external_ids = sqlx::query_as(
            "SELECT provider, external_id FROM external_ids WHERE item_id = ? ORDER BY provider",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let ancestors = sqlx::query_as(
            "WITH RECURSIVE up(id, kind, title, parent_id, depth) AS (
                SELECT id, kind, title, parent_id, 0 FROM media_items WHERE id = (SELECT parent_id FROM media_items WHERE id = ?)
                UNION ALL SELECT m.id, m.kind, m.title, m.parent_id, up.depth + 1 FROM media_items m JOIN up ON m.id = up.parent_id)
             SELECT id, kind, title FROM up ORDER BY depth DESC",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        // Listed in the order playback would choose them.
        let file_rows: Vec<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT f.id, f.path, f.size_bytes, f.container, f.duration_ms, f.bitrate, f.width, f.height,
                    f.missing_since IS NOT NULL AS missing,
                    COALESCE(f.id = (SELECT u.preferred_file_id FROM user_item_data u WHERE u.item_id = m.item_id AND u.user_id = ?), 0) AS preferred
             FROM media_item_files m JOIN media_files f ON f.id = m.file_id WHERE m.item_id = ?
             ORDER BY f.missing_since IS NOT NULL, {}, f.path",
            crate::best_file_order(self.user_id)
        )))
        .bind(self.user_id)
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let mut files = Vec::with_capacity(file_rows.len());
        for f in file_rows {
            let streams = sqlx::query_as(
                "SELECT stream_index, kind, codec, profile, language, title, width, height, frame_rate, hdr, channels,
                        channel_layout, sample_rate, bit_depth, is_default, is_forced
                 FROM media_streams WHERE file_id = ? ORDER BY stream_index",
            )
            .bind(f.id)
            .fetch_all(&self.pool)
            .await?;
            let subtitles = sqlx::query_as(
                "SELECT path, format, language, is_forced FROM external_subtitles WHERE file_id = ? ORDER BY path",
            )
            .bind(f.id)
            .fetch_all(&self.pool)
            .await?;
            files.push(FileDetail {
                file: f,
                streams,
                subtitles,
            });
        }
        Ok(ItemDetail {
            summary,
            original_title: extra.original_title,
            tagline: extra.tagline,
            content_rating: extra.content_rating,
            match_status: extra.match_status,
            locked_fields: serde_json::from_str(&extra.locked_fields).unwrap_or_default(),
            genres,
            credits,
            external_ids,
            ancestors,
            files,
        })
    }

    /// Apply a manual edit. Edited fields are locked so that automatic
    /// metadata never overwrites them.
    pub async fn edit_item(&self, id: i64, edit: &ItemEdit) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        let locked: String =
            sqlx::query_scalar("SELECT locked_fields FROM media_items WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| DbError::not_found("item", id))?;
        let mut locked: Vec<String> = serde_json::from_str(&locked).unwrap_or_default();
        let mut lock = |f: &str| {
            if !locked.iter().any(|l| l == f) {
                locked.push(f.to_string());
            }
        };
        if let Some(t) = &edit.title {
            let t = t.trim();
            if t.is_empty() {
                return Err(DbError::Invalid("title must not be empty".into()));
            }
            crate::metadata::remember_alias(&mut tx, id).await?;
            sqlx::query("UPDATE media_items SET title = ?, sort_title = ? WHERE id = ?")
                .bind(t)
                .bind(sort_title(t))
                .bind(id)
                .execute(&mut *tx)
                .await?;
            lock("title");
        }
        macro_rules! set {
            ($field:ident, $col:literal) => {
                if let Some(v) = &edit.$field {
                    sqlx::query(concat!(
                        "UPDATE media_items SET ",
                        $col,
                        " = ? WHERE id = ?"
                    ))
                    .bind(v.clone())
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                    lock($col);
                }
            };
        }
        set!(original_title, "original_title");
        set!(year, "year");
        set!(overview, "overview");
        set!(tagline, "tagline");
        set!(rating, "rating");
        set!(content_rating, "content_rating");
        if let Some(genres) = &edit.genres {
            sqlx::query("DELETE FROM item_genres WHERE item_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            for g in genres.iter().map(|g| g.trim()).filter(|g| !g.is_empty()) {
                sqlx::query("INSERT OR IGNORE INTO genres (name) VALUES (?)")
                    .bind(g)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT OR IGNORE INTO item_genres (item_id, genre_id) SELECT ?, id FROM genres WHERE name = ?")
                    .bind(id)
                    .bind(g)
                    .execute(&mut *tx)
                    .await?;
            }
            lock("genres");
        }
        sqlx::query("UPDATE media_items SET locked_fields = ?, match_status = 'manual', updated_at = ? WHERE id = ?")
            .bind(serde_json::to_string(&locked)?)
            .bind(now())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Distinct genres used in a library, for filters.
    pub async fn genres(&self, library_id: Option<i64>) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT g.name FROM genres g JOIN item_genres ig ON ig.genre_id = g.id JOIN media_items i ON i.id = ig.item_id
             WHERE ?1 IS NULL OR i.library_id = ?1 ORDER BY g.name",
        )
        .bind(library_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[derive(sqlx::FromRow)]
struct ItemExtra {
    original_title: Option<String>,
    tagline: Option<String>,
    content_rating: Option<String>,
    match_status: String,
    locked_fields: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    pub person_id: i64,
    pub name: String,
    pub role: String,
    pub character: Option<String>,
    pub photo_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ExternalId {
    pub provider: String,
    pub external_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ItemRef {
    pub id: i64,
    pub kind: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    pub id: i64,
    pub path: String,
    pub size_bytes: i64,
    pub container: Option<String>,
    pub duration_ms: Option<i64>,
    pub bitrate: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub missing: bool,
    /// The version the user chose to play.
    pub preferred: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDetail {
    #[serde(flatten)]
    pub file: FileRow,
    pub streams: Vec<StreamRecord>,
    pub subtitles: Vec<SubtitleRecord>,
}

/// Everything shown on an item's detail page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    #[serde(flatten)]
    pub summary: ItemSummary,
    pub original_title: Option<String>,
    pub tagline: Option<String>,
    pub content_rating: Option<String>,
    pub match_status: String,
    pub locked_fields: Vec<String>,
    pub genres: Vec<String>,
    pub credits: Vec<Credit>,
    pub external_ids: Vec<ExternalId>,
    /// Parents from the top (show → season).
    pub ancestors: Vec<ItemRef>,
    pub files: Vec<FileDetail>,
}

/// A manual metadata edit; `None` leaves a field unchanged.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemEdit {
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub tagline: Option<String>,
    pub rating: Option<f64>,
    pub content_rating: Option<String>,
    pub genres: Option<Vec<String>>,
}
