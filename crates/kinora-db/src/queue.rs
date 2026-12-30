//! Which items to queue when the user plays something from the library.

use crate::{Database, DbError, DbResult};

/// A playable item with its best file, for the play queue.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct QueueRow {
    pub item_id: i64,
    pub show_id: Option<i64>,
    pub kind: String,
    pub title: String,
    pub runtime_ms: Option<i64>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    /// Show title for episodes, artist for tracks.
    pub context: Option<String>,
    pub path: String,
}

impl QueueRow {
    /// "Show · S01E02" for episodes, the artist for tracks.
    pub fn subtitle(&self) -> Option<String> {
        match (self.kind.as_str(), self.season_number, self.episode_number) {
            ("episode", Some(s), Some(e)) => Some(match &self.context {
                Some(show) => format!("{show} · S{s:02}E{e:02}"),
                None => format!("S{s:02}E{e:02}"),
            }),
            _ => self.context.clone(),
        }
    }
}

const SELECT_HEAD: &str = "SELECT * FROM (
    SELECT i.id AS item_id, i.kind, i.title, i.runtime_ms, COALESCE(i.season_number, p.season_number) AS season_number, i.episode_number,
           CASE WHEN i.kind = 'episode' AND gp.kind = 'show' THEN gp.id END AS show_id,
           gp.title AS context, i.sort_title, i.disc_number, i.track_number,
           p.year AS parent_year, p.sort_title AS parent_sort, p.season_number AS parent_season,
           (SELECT f.path FROM media_item_files m JOIN media_files f ON f.id = m.file_id
             WHERE m.item_id = i.id AND f.missing_since IS NULL
             ORDER BY ";
const SELECT_TAIL: &str = " LIMIT 1) AS path
    FROM media_items i
    LEFT JOIN media_items p ON p.id = i.parent_id
    LEFT JOIN media_items gp ON gp.id = p.parent_id
    WHERE ";

impl Database {
    /// The queue for playing `item_id`, and where in it to start:
    ///
    /// - an episode: the rest of its show, in order (specials last);
    /// - a season or show: all its episodes;
    /// - a track: its album; an album: its tracks; an artist: every album
    ///   by year;
    /// - a movie or video: just that item.
    ///
    /// Items whose files are all missing are left out.
    pub async fn queue_for_item(&self, item_id: i64) -> DbResult<(Vec<QueueRow>, usize)> {
        let (kind, parent, grandparent): (String, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT i.kind, i.parent_id, p.parent_id FROM media_items i
             LEFT JOIN media_items p ON p.id = i.parent_id WHERE i.id = ?",
        )
        .bind(item_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("item", item_id))?;

        // Filters use the inner query's aliases; orders the outer columns.
        const SHOW: &str = "kind = 'episode'";
        const SHOW_ORDER: &str = "parent_season = 0, parent_season, episode_number, sort_title";
        const ALBUM: &str = "kind = 'track'";
        const ALBUM_ORDER: &str = "disc_number, track_number, sort_title";
        let (scope, key, keep, order) = match (kind.as_str(), parent, grandparent) {
            ("episode", _, Some(show)) => ("gp.id = ?", show, SHOW, SHOW_ORDER),
            ("show", ..) => ("gp.id = ?", item_id, SHOW, SHOW_ORDER),
            ("season", ..) => ("p.id = ?", item_id, SHOW, SHOW_ORDER),
            ("track", Some(album), _) => ("p.id = ?", album, ALBUM, ALBUM_ORDER),
            ("album", ..) => ("p.id = ?", item_id, ALBUM, ALBUM_ORDER),
            ("artist", ..) => (
                "gp.id = ?",
                item_id,
                ALBUM,
                "parent_year IS NULL, parent_year, parent_sort, disc_number, track_number, sort_title",
            ),
            // Movies, videos, and episodes or tracks without the usual parents.
            _ => ("i.id = ?", item_id, "1", "item_id"),
        };
        let sql = format!(
            "{SELECT_HEAD}{}{SELECT_TAIL}{scope}) WHERE path IS NOT NULL AND {keep} ORDER BY {order}",
            crate::best_file_order(self.user_id)
        );
        let rows: Vec<QueueRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(key)
            .fetch_all(&self.pool)
            .await?;
        let start = rows.iter().position(|r| r.item_id == item_id).unwrap_or(0);
        Ok((rows, start))
    }
}
