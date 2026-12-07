//! Search across every library at once.

use sqlx::{QueryBuilder, Sqlite};

use crate::browse::fts_query;
use crate::{Database, DbResult, ItemSummary};

/// Kinds worth finding by name; seasons are only "Season 1" and the like.
const SEARCHABLE: &str = "'movie', 'video', 'show', 'episode', 'artist', 'album', 'track'";

impl Database {
    /// The ids of the best matches, at most `per_kind` of each kind.
    pub(crate) fn search_ids_query(&self, fts: &str, per_kind: i64) -> QueryBuilder<Sqlite> {
        let mut b = QueryBuilder::new(
            "SELECT id FROM (
               SELECT i.id, ROW_NUMBER() OVER (PARTITION BY i.kind ORDER BY r.rank, i.sort_title) AS n, r.rank
               FROM (SELECT rowid AS id, bm25(media_items_fts, 10.0, 6.0, 1.0) AS rank
                     FROM media_items_fts WHERE media_items_fts MATCH ",
        );
        b.push_bind(fts.to_string());
        b.push(format!(
            ") r JOIN media_items i ON i.id = r.id WHERE i.kind IN ({SEARCHABLE})) WHERE n <= "
        ));
        b.push_bind(per_kind);
        b.push(" ORDER BY rank");
        b
    }

    /// Items whose title, original title or overview match `text`, best
    /// first: title matches rank above overview matches. At most
    /// `per_kind` results of each kind.
    pub async fn search(&self, text: &str, per_kind: i64) -> DbResult<Vec<ItemSummary>> {
        let Some(fts) = fts_query(text) else {
            return Ok(vec![]);
        };
        let mut b = self.search_ids_query(&fts, per_kind);
        let ids: Vec<i64> = b.build_query_scalar().fetch_all(&self.pool).await?;
        self.items_in_order(&ids).await
    }
}
