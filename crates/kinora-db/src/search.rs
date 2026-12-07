//! Search across every library at once.

use crate::browse::fts_query;
use crate::{Database, DbResult, ItemSummary};

/// Kinds worth finding by name; seasons are only "Season 1" and the like.
const SEARCHABLE: &str = "'movie', 'video', 'show', 'episode', 'artist', 'album', 'track'";

/// The query behind [`Database::search`]. The full-text match drives it, so
/// the item table is read by primary key, not scanned; `query_plans` checks
/// that with `EXPLAIN QUERY PLAN`.
pub(crate) fn search_sql() -> String {
    format!(
        "SELECT id FROM (
           SELECT i.id, ROW_NUMBER() OVER (PARTITION BY i.kind ORDER BY r.rank, i.sort_title) AS n, r.rank
           FROM (SELECT rowid AS id, bm25(media_items_fts, 10.0, 6.0, 1.0) AS rank
                 FROM media_items_fts WHERE media_items_fts MATCH ?) r
           JOIN media_items i ON i.id = r.id
           WHERE i.kind IN ({SEARCHABLE})
         ) WHERE n <= ? ORDER BY rank"
    )
}

impl Database {
    /// Items whose title, original title or overview match `text`, best
    /// first: title matches rank above overview matches. At most
    /// `per_kind` results of each kind.
    pub async fn search(&self, text: &str, per_kind: i64) -> DbResult<Vec<ItemSummary>> {
        let Some(fts) = fts_query(text) else {
            return Ok(vec![]);
        };
        let sql = search_sql();
        let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(fts)
            .bind(per_kind)
            .fetch_all(&self.pool)
            .await?;
        self.items_in_order(&ids).await
    }
}
