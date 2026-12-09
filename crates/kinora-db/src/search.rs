//! Search across every library at once.

use serde::{Deserialize, Serialize};
use sqlx::{QueryBuilder, Sqlite};

use crate::browse::fts_query;
use crate::{Database, DbResult, ItemSummary};

/// Kinds worth finding by name; seasons are only "Season 1" and the like.
const SEARCH_KINDS: [&str; 7] = [
    "movie", "video", "show", "episode", "artist", "album", "track",
];

/// The most matches of one kind a page asks for.
const MAX_PER_KIND: i64 = 200;

/// The most matches of each kind a page skips. A search matches the whole
/// index in one go, so nothing a caller sends is allowed to make it skip
/// beyond this.
const MAX_OFFSET: i64 = 100_000;

/// How many items of one kind match a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SearchCount {
    pub kind: String,
    pub total: i64,
}

/// One page of a search, with how many items of every requested kind
/// match in all.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub items: Vec<ItemSummary>,
    pub counts: Vec<SearchCount>,
}

/// A page of the search across every library. `kinds` empty means every
/// kind, `limit` is the page size for each kind and `offset` the number of
/// that kind's matches skipped.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

/// The kinds a query asks for, in the order search ranks them; empty when
/// every named kind is unknown.
fn requested_kinds(kinds: &[String]) -> Vec<String> {
    if kinds.is_empty() {
        return SEARCH_KINDS.iter().map(|k| (*k).to_string()).collect();
    }
    SEARCH_KINDS
        .iter()
        .filter(|k| kinds.iter().any(|asked| asked == *k))
        .map(|k| (*k).to_string())
        .collect()
}

/// Push an `IN (?, ?, …)` list. The caller passes a non-empty list.
fn push_kinds(b: &mut QueryBuilder<Sqlite>, kinds: &[String]) {
    b.push("(");
    let mut list = b.separated(", ");
    for kind in kinds {
        list.push_bind(kind.clone());
    }
    list.push_unseparated(")");
}

impl Database {
    /// The ids of each requested kind's matches from `offset` to
    /// `offset + limit`, best first. The window is per kind, so a page of
    /// one kind never takes another kind's place; the rank, title and id
    /// make the order stable, so walking the pages lists each match once.
    pub(crate) fn search_ids_query(
        &self,
        fts: &str,
        kinds: &[String],
        limit: i64,
        offset: i64,
    ) -> QueryBuilder<Sqlite> {
        let mut b = QueryBuilder::new(
            "SELECT id FROM (
               SELECT i.id, ROW_NUMBER() OVER (PARTITION BY i.kind ORDER BY r.rank, i.sort_title, i.id) AS n,
                      r.rank, i.sort_title
               FROM (SELECT rowid AS id, bm25(media_items_fts, 10.0, 6.0, 1.0) AS rank
                     FROM media_items_fts WHERE media_items_fts MATCH ",
        );
        b.push_bind(fts.to_string());
        b.push(") r JOIN media_items i ON i.id = r.id WHERE i.kind IN ");
        push_kinds(&mut b, kinds);
        b.push(") WHERE n > ");
        b.push_bind(offset);
        b.push(" AND n <= ");
        b.push_bind(offset.saturating_add(limit));
        b.push(" ORDER BY rank, sort_title, id");
        b
    }

    /// How many matches each requested kind has, over the whole index (not
    /// just a page). Reads the full-text index and the items by id.
    pub(crate) fn search_counts_query(&self, fts: &str, kinds: &[String]) -> QueryBuilder<Sqlite> {
        let mut b = QueryBuilder::new(
            "SELECT i.kind, COUNT(*) AS total
             FROM (SELECT rowid AS id FROM media_items_fts WHERE media_items_fts MATCH ",
        );
        b.push_bind(fts.to_string());
        b.push(") r JOIN media_items i ON i.id = r.id WHERE i.kind IN ");
        push_kinds(&mut b, kinds);
        b.push(" GROUP BY i.kind ORDER BY i.kind");
        b
    }

    /// Items whose title, original title or overview match the query's text,
    /// best first: title matches rank above overview matches. A page of each
    /// requested kind, plus how many items of each match in all.
    pub async fn search(&self, query: &SearchQuery) -> DbResult<SearchResults> {
        let Some(fts) = fts_query(&query.text) else {
            return Ok(SearchResults::default());
        };
        let kinds = requested_kinds(&query.kinds);
        if kinds.is_empty() {
            return Ok(SearchResults::default());
        }
        let limit = query.limit.unwrap_or(24).clamp(1, MAX_PER_KIND);
        let offset = query.offset.unwrap_or(0).clamp(0, MAX_OFFSET);
        let mut b = self.search_ids_query(&fts, &kinds, limit, offset);
        let ids: Vec<i64> = b.build_query_scalar().fetch_all(&self.pool).await?;
        let mut c = self.search_counts_query(&fts, &kinds);
        let counts: Vec<SearchCount> = c.build_query_as().fetch_all(&self.pool).await?;
        let items = self.items_in_order(&ids).await?;
        Ok(SearchResults { items, counts })
    }
}
