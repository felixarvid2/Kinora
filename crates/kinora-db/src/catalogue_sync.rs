//! Portable progress is a small allow-list, never the serialized playback row.
use crate::{Database, DbError, DbResult, now};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CataloguePoint {
    pub location: String,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub updated_at: i64,
    pub completed: bool,
}

const LIMIT: usize = 150;
fn portable(key: &str) -> bool {
    let Some(path) = key.strip_prefix("kinora-stream://v1/org.kinora.open-streams/") else {
        return false;
    };
    let parts: Vec<_> = path.split('/').collect();
    let id = match parts.as_slice() {
        ["movie", id] => *id,
        ["series", id, s, e] if s.parse::<u16>().is_ok() && e.parse::<u16>().is_ok() => *id,
        _ => return false,
    };
    if let Some(imdb) = id.strip_prefix("tt") {
        return (5..=12).contains(&imdb.len()) && imdb.bytes().all(|b| b.is_ascii_digit());
    }
    id.strip_prefix("ia%3A").is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 100
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}

impl Database {
    pub async fn catalogue_points(&self) -> DbResult<Vec<CataloguePoint>> {
        let mut points:Vec<CataloguePoint>=sqlx::query_as(
        "WITH events AS (
           SELECT location,position_ms,duration_ms,updated_at,0 AS completed FROM playback_positions
           WHERE user_id=?1 AND position_ms>0 AND location GLOB 'kinora-stream://v1/org.kinora.open-streams/*'
           UNION ALL
           SELECT location,0,duration_ms,COALESCE(ended_at,started_at),1 FROM watch_history
           WHERE user_id=?1 AND completed=1 AND location GLOB 'kinora-stream://v1/org.kinora.open-streams/*'
         ), ranked AS (SELECT *, ROW_NUMBER() OVER (PARTITION BY location ORDER BY updated_at DESC,completed DESC) AS rank FROM events)
         SELECT * FROM ranked WHERE rank=1 ORDER BY updated_at DESC,location LIMIT 500")
        .bind(self.user_id).fetch_all(&self.pool).await?;
        points.retain(|p| portable(&p.location));
        points.truncate(LIMIT);
        Ok(points)
    }

    /// Compare inside the same write transaction as the update so an
    /// in-flight response cannot undo a more recent local seek or rewatch.
    pub async fn merge_catalogue(&self, points: &[CataloguePoint]) -> DbResult<usize> {
        if points.len() > LIMIT
            || points.iter().any(|p| {
                !portable(&p.location)
                    || p.updated_at <= 0
                    || p.updated_at > now() + 300
                    || !(0..=604800000).contains(&p.position_ms)
                    || p.completed != (p.position_ms == 0)
                    || p.duration_ms.is_some_and(|d| !(0..=604800000).contains(&d))
            })
        {
            return Err(DbError::Invalid("invalid catalogue progress".into()));
        }
        let mut tx = self.write_tx().await?;
        let mut changed = 0;
        for p in points {
            let previous:Option<(i64,bool,i64)>=sqlx::query_as(
              "SELECT * FROM (
                 SELECT updated_at AS stamp,0 AS done,position_ms AS pos FROM playback_positions WHERE user_id=?1 AND location=?2
                 UNION ALL
                 SELECT COALESCE(ended_at,started_at),1,0 FROM watch_history WHERE user_id=?1 AND location=?2 AND completed=1
               ) ORDER BY stamp DESC,done DESC,pos DESC LIMIT 1")
              .bind(self.user_id).bind(&p.location).fetch_optional(&mut *tx).await?;
            if previous.is_some_and(|old| old >= (p.updated_at, p.completed, p.position_ms)) {
                continue;
            }
            if p.completed {
                sqlx::query("DELETE FROM playback_positions WHERE user_id=? AND location=?")
                    .bind(self.user_id)
                    .bind(&p.location)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("INSERT INTO watch_history (user_id,location,started_at,ended_at,duration_ms,position_ms,completed) VALUES (?1,?2,?3,?3,?4,COALESCE(?4,0),1)")
                  .bind(self.user_id).bind(&p.location).bind(p.updated_at).bind(p.duration_ms).execute(&mut *tx).await?;
            } else {
                sqlx::query("INSERT INTO playback_positions(user_id,location,position_ms,duration_ms,updated_at) VALUES(?,?,?,?,?)
                  ON CONFLICT(user_id,location) DO UPDATE SET position_ms=excluded.position_ms,duration_ms=excluded.duration_ms,updated_at=excluded.updated_at")
                  .bind(self.user_id).bind(&p.location).bind(p.position_ms).bind(p.duration_ms).bind(p.updated_at).execute(&mut *tx).await?;
            }
            changed += 1;
        }
        tx.commit().await?;
        Ok(changed)
    }
}
