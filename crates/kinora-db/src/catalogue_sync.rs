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
    #[serde(default, skip_serializing_if = "zero")]
    pub mark: i64,
}

fn zero(mark: &i64) -> bool {
    *mark == 0
}

// Peers through 2.7 reject unknown fields and cannot express a reset.
// Do not let a legacy checkpoint overwrite a newer manual decision.
pub fn legacy_points(points: &mut Vec<CataloguePoint>) {
    points.retain(|p| p.completed || p.position_ms > 0);
    for p in points {
        p.mark = 0;
    }
}

const LIMIT: usize = 150;
pub fn portable_catalogue_key(key: &str) -> bool {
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
        let mut tx = self.pool.begin().await?;
        let points = self.read_points(&mut tx, LIMIT).await?;
        tx.commit().await?;
        Ok(points)
    }

    // A finish or manual mark clears the checkpoint. If a positive
    // checkpoint exists in the same second it represents a rewatch.
    // Keep this ordering in sync with latest().
    async fn read_points(&self, tx: &mut Tx, limit: usize) -> DbResult<Vec<CataloguePoint>> {
        let mut points: Vec<CataloguePoint> = sqlx::query_as(
        "WITH ranked AS (
           SELECT *, ROW_NUMBER() OVER (PARTITION BY location ORDER BY updated_at DESC, actual DESC, completed ASC) AS rank
           FROM catalogue_events WHERE user_id=?1 AND location GLOB 'kinora-stream://v1/org.kinora.open-streams/*'
         )
         SELECT r.*, COALESCE(m.mark,0) AS mark FROM ranked r
         LEFT JOIN catalogue_marks m USING (user_id, location) WHERE rank=1
         ORDER BY r.updated_at DESC, r.location LIMIT ?2")
        .bind(self.user_id).bind((limit + 350) as i64).fetch_all(&mut **tx).await?;
        points.retain(|p| portable_catalogue_key(&p.location));
        points.truncate(limit);
        Ok(points)
    }

    /// Compare inside the same write transaction as the update so an
    /// in-flight response cannot undo a more recent local seek or rewatch.
    pub async fn merge_catalogue(&self, points: &[CataloguePoint]) -> DbResult<usize> {
        check(points, LIMIT)?;
        let mut tx = self.write_tx().await?;
        let mut changed = 0;
        for p in points {
            if self.latest(&mut tx, &p.location).await?.is_some_and(|old| {
                (old.mark, old.updated_at, old.completed, old.position_ms)
                    >= (p.mark, p.updated_at, p.completed, p.position_ms)
            }) {
                continue;
            }
            self.replace_point(&mut tx, p).await?;
            changed += 1;
        }
        tx.commit().await?;
        Ok(changed)
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CatalogueBatch {
    pub points: Vec<CataloguePoint>,
    pub base: Vec<CataloguePoint>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct CatalogueConflict {
    pub local: CataloguePoint,
    pub remote: CataloguePoint,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogueDecision {
    pub conflict: CatalogueConflict,
    pub keep_local: bool,
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct CatalogueResult {
    pub changed: usize,
    pub conflicts: Vec<CatalogueConflict>,
}

pub(crate) type Tx = sqlx::Transaction<'static, sqlx::Sqlite>;

fn find<'a>(points: &'a [CataloguePoint], key: &str) -> Option<&'a CataloguePoint> {
    points.iter().find(|p| p.location == key)
}

fn same(a: &CataloguePoint, b: &CataloguePoint) -> bool {
    a.mark == b.mark
        && a.location == b.location
        && a.position_ms == b.position_ms
        && a.completed == b.completed
}

fn check(points: &[CataloguePoint], limit: usize) -> DbResult<()> {
    let mut keys = std::collections::HashSet::new();
    if points.len() > limit
        || points.iter().any(|p| {
            !keys.insert(&p.location)
                || !portable_catalogue_key(&p.location)
                || p.updated_at <= 0
                || p.updated_at > now() + 300
                || !(0..=604800000).contains(&p.position_ms)
                || !(0..=1_000_000_000).contains(&p.mark)
                || (p.completed && p.position_ms != 0)
                || (!p.completed && p.position_ms == 0 && (p.mark == 0 || p.mark & 1 == 1))
                || p.duration_ms.is_some_and(|d| !(0..=604800000).contains(&d))
        })
    {
        return Err(DbError::Invalid("invalid catalogue progress".into()));
    }
    Ok(())
}

impl Database {
    async fn latest(&self, tx: &mut Tx, key: &str) -> DbResult<Option<CataloguePoint>> {
        Ok(sqlx::query_as(
            "SELECT e.*, COALESCE(m.mark,0) AS mark
             FROM catalogue_events e LEFT JOIN catalogue_marks m USING (user_id,location)
             WHERE e.user_id=?1 AND e.location=?2
             ORDER BY e.updated_at DESC, e.actual DESC, e.completed ASC LIMIT 1",
        )
        .bind(self.user_id)
        .bind(key)
        .fetch_optional(&mut **tx)
        .await?)
    }

    async fn replace_point(&self, tx: &mut Tx, p: &CataloguePoint) -> DbResult<()> {
        if p.mark > 0 {
            let newer = sqlx::query(
                "INSERT INTO catalogue_marks(user_id,location,mark,updated_at)
                VALUES(?,?,?,?) ON CONFLICT(user_id,location) DO UPDATE SET mark=excluded.mark,
                updated_at=excluded.updated_at WHERE catalogue_marks.mark < excluded.mark",
            )
            .bind(self.user_id)
            .bind(&p.location)
            .bind(p.mark)
            .bind(p.updated_at)
            .execute(&mut **tx)
            .await?;
            if newer.rows_affected() > 0 && p.mark & 1 == 0 {
                sqlx::query("UPDATE watch_history SET completed=0 WHERE user_id=? AND location=? AND completed=1")
                    .bind(self.user_id).bind(&p.location).execute(&mut **tx).await?;
            } else if newer.rows_affected() > 0 && p.mark & 1 == 1 && p.position_ms > 0 {
                // A new device may first hear about a manual completion
                // after the viewer has already started a rewatch offline.
                // Keep the tick and the newer in-progress checkpoint.
                sqlx::query(
                    "INSERT INTO watch_history (user_id,location,started_at,ended_at,completed)
                    SELECT ?1,?2,?3,?3,1 WHERE NOT EXISTS
                    (SELECT 1 FROM watch_history WHERE user_id=?1 AND location=?2 AND completed=1)",
                )
                .bind(self.user_id)
                .bind(&p.location)
                .bind(p.updated_at - 1)
                .execute(&mut **tx)
                .await?;
            }
        }
        // Keep prior watch history. A deliberate rewatch must sort after
        // a completed entry even with skewed clocks or same-second edits.
        if p.position_ms == 0 {
            sqlx::query("UPDATE playback_positions SET position_ms=0, updated_at=? WHERE user_id=? AND location=?")
                .bind(p.updated_at).bind(self.user_id).bind(&p.location).execute(&mut **tx).await?;
            if !p.completed {
                return Ok(());
            }
            sqlx::query("INSERT INTO watch_history (user_id,location,started_at,ended_at,duration_ms,position_ms,completed) VALUES (?1,?2,?3,?3,?4,COALESCE(?4,0),1)")
                .bind(self.user_id).bind(&p.location).bind(p.updated_at).bind(p.duration_ms).execute(&mut **tx).await?;
        } else {
            sqlx::query("INSERT INTO playback_positions(user_id,location,position_ms,duration_ms,updated_at) VALUES(?1,?2,?3,?4,
                MAX(?5,COALESCE((SELECT MAX(COALESCE(ended_at,started_at))+1 FROM watch_history WHERE user_id=?1 AND location=?2 AND completed=1),0)))
                ON CONFLICT(user_id,location) DO UPDATE SET position_ms=excluded.position_ms,duration_ms=excluded.duration_ms,updated_at=excluded.updated_at")
                .bind(self.user_id).bind(&p.location).bind(p.position_ms).bind(p.duration_ms).bind(p.updated_at).execute(&mut **tx).await?;
        }
        Ok(())
    }

    /// Compare and write atomically. Concurrent clients with the same base
    /// cannot overwrite each other's edits. Include older requested items
    /// even if other devices have pushed them off the latest page.
    pub async fn exchange_catalogue(
        &self,
        batch: &CatalogueBatch,
    ) -> DbResult<Vec<CataloguePoint>> {
        let mut tx = self.write_tx().await?;
        let (result, _) = self.exchange_points(&mut tx, batch, LIMIT).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub(crate) async fn exchange_points(
        &self,
        tx: &mut Tx,
        batch: &CatalogueBatch,
        limit: usize,
    ) -> DbResult<(Vec<CataloguePoint>, bool)> {
        let mut changed = false;
        check(&batch.points, limit)?;
        check(&batch.base, limit)?;
        let mut result = Vec::new();
        for p in &batch.points {
            let base = find(&batch.base, &p.location);
            let current = self.latest(tx, &p.location).await?;
            if current.as_ref().is_none_or(|c| {
                p.mark > c.mark || (p.mark == c.mark && Some(c) == base && !same(c, p))
            }) {
                self.replace_point(tx, p).await?;
                changed = true;
                result.extend(self.latest(tx, &p.location).await?);
            } else {
                result.extend(current);
            }
        }
        let requested: std::collections::HashSet<_> =
            batch.points.iter().map(|p| &p.location).collect();
        for p in self.read_points(tx, limit).await? {
            if !requested.contains(&p.location) {
                result.push(p);
            }
        }
        Ok((result, changed))
    }

    pub async fn catalogue_batch(
        &self,
        server: &crate::RemoteServer,
        decision: Option<&CatalogueDecision>,
    ) -> DbResult<CatalogueBatch> {
        self.batch_with_limit(server, decision, LIMIT).await
    }

    pub(crate) async fn batch_with_limit(
        &self,
        server: &crate::RemoteServer,
        decision: Option<&CatalogueDecision>,
        limit: usize,
    ) -> DbResult<CatalogueBatch> {
        let mut tx = self.pool.begin().await?;
        let mut points = self.read_points(&mut tx, limit).await?;
        // A server-side edit can bring a much older title back onto its
        // latest page. A choice for that title must still round-trip.
        if let Some(choice) = decision {
            let key = &choice.conflict.local.location;
            if portable_catalogue_key(key)
                && find(&points, key).is_none()
                && let Some(point) = self.latest(&mut tx, key).await?
            {
                points.truncate(limit - 1);
                points.push(point);
            }
        }
        let mut base: Vec<CataloguePoint> = sqlx::query_as(
            "SELECT * FROM catalogue_base WHERE user_id=? AND server_id=? AND account=?",
        )
        .bind(self.user_id)
        .bind(server.id)
        .bind(&server.username)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        base.retain(|p| find(&points, &p.location).is_some());
        if let Some(CatalogueDecision {
            conflict,
            keep_local: true,
        }) = decision
        {
            let key = &conflict.local.location;
            if *key == conflict.remote.location && find(&points, key) == Some(&conflict.local) {
                base.retain(|p| p.location != *key);
                base.push(conflict.remote.clone());
            }
        }
        Ok(CatalogueBatch { points, base })
    }

    pub async fn accept_catalogue(
        &self,
        server: &crate::RemoteServer,
        sent: &CatalogueBatch,
        reply: &[CataloguePoint],
        decision: Option<&CatalogueDecision>,
    ) -> DbResult<CatalogueResult> {
        let mut tx = self.write_tx().await?;
        let result = self
            .accept_points(&mut tx, server, sent, reply, decision, LIMIT)
            .await?;
        tx.commit().await?;
        Ok(result)
    }

    pub(crate) async fn accept_points(
        &self,
        tx: &mut Tx,
        server: &crate::RemoteServer,
        sent: &CatalogueBatch,
        reply: &[CataloguePoint],
        decision: Option<&CatalogueDecision>,
        limit: usize,
    ) -> DbResult<CatalogueResult> {
        check(reply, limit * 2)?;
        let mut result = CatalogueResult::default();
        for p in reply {
            let current = self.latest(tx, &p.location).await?;
            let submitted = find(&sent.points, &p.location);
            let base = find(&sent.base, &p.location);
            if let Some(local) = &current
                && !same(local, p)
            {
                if local.mark > p.mark {
                    // A reset or manual completion happened after the request.
                    continue;
                }
                let chose_remote = decision.is_some_and(|d| {
                    !d.keep_local && d.conflict.local == *local && d.conflict.remote == *p
                });
                if submitted.is_some_and(|s| same(s, p)) {
                    // Local playback advanced in flight. Acknowledge the sent
                    // version, leaving newer changes for the next exchange.
                } else if p.mark > local.mark
                    || chose_remote
                    || base.is_some_and(|b| same(b, local))
                {
                    self.replace_point(tx, p).await?;
                    result.changed += 1;
                } else {
                    result.conflicts.push(CatalogueConflict {
                        local: local.clone(),
                        remote: p.clone(),
                    });
                    continue;
                }
            } else if current.is_none() {
                if submitted.is_some() {
                    continue;
                }
                self.replace_point(tx, p).await?;
                result.changed += 1;
            }
            if base == Some(p) && decision.is_none() {
                continue;
            }
            sqlx::query("INSERT OR REPLACE INTO catalogue_base(user_id,server_id,account,location,position_ms,duration_ms,updated_at,completed,mark) VALUES(?,?,?,?,?,?,?,?,?)")
                .bind(self.user_id).bind(server.id).bind(&server.username).bind(&p.location).bind(p.position_ms)
                .bind(p.duration_ms).bind(p.updated_at).bind(p.completed).bind(p.mark).execute(&mut **tx).await?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/2";
    fn at(position_ms: i64) -> CataloguePoint {
        CataloguePoint {
            location: KEY.into(),
            position_ms,
            duration_ms: Some(3600000),
            updated_at: now(),
            completed: position_ms == 0,
            mark: 0,
        }
    }

    #[tokio::test]
    async fn keep_local_can_resolve_a_title_outside_the_recent_page() {
        let local = Database::open_in_memory().await.unwrap();
        let login = local
            .add_remote_server("TV", "https://home.test", "test", "id")
            .await
            .unwrap();
        let mut older = at(10000);
        older.updated_at -= 120;
        let newer = (0..LIMIT)
            .map(|id| CataloguePoint {
                location: format!(
                    "kinora-stream://v1/org.kinora.open-streams/movie/tt{:07}",
                    id
                ),
                ..at(1000)
            })
            .collect::<Vec<_>>();
        local
            .merge_catalogue(std::slice::from_ref(&older))
            .await
            .unwrap();
        local.merge_catalogue(&newer).await.unwrap();
        let batch = local.catalogue_batch(&login, None).await.unwrap();
        assert!(find(&batch.points, KEY).is_none());
        let reply = [at(30000)];
        let conflict = local
            .accept_catalogue(&login, &batch, &reply, None)
            .await
            .unwrap()
            .conflicts
            .remove(0);
        let decision = CatalogueDecision {
            conflict,
            keep_local: true,
        };
        let batch = local
            .catalogue_batch(&login, Some(&decision))
            .await
            .unwrap();
        assert_eq!(batch.points.len(), LIMIT);
        assert_eq!(find(&batch.points, KEY), Some(&older));
        assert_eq!(find(&batch.base, KEY), Some(&reply[0]));
    }

    #[tokio::test]
    async fn concurrent_offline_edits_require_an_explicit_choice_and_recheck_both_sides() {
        let server = Database::open_in_memory().await.unwrap();
        let local = Database::open_in_memory().await.unwrap();
        let login = local
            .add_remote_server("TV", "https://home.test", "test", "id")
            .await
            .unwrap();
        let batch = |points, base| CatalogueBatch { points, base };
        let initial = at(720000);
        let got = server
            .exchange_catalogue(&batch(vec![initial.clone()], vec![]))
            .await
            .unwrap();
        let second = server
            .create_user("Second", "test hash", false)
            .await
            .unwrap();
        assert!(
            server
                .for_user(second.id)
                .catalogue_points()
                .await
                .unwrap()
                .is_empty()
        );
        local
            .accept_catalogue(&login, &CatalogueBatch::default(), &got, None)
            .await
            .unwrap();
        let away = at(1740000);
        let other = at(800000);
        local
            .exchange_catalogue(&batch(vec![away.clone()], got.clone()))
            .await
            .unwrap();
        server
            .exchange_catalogue(&batch(vec![other.clone()], got))
            .await
            .unwrap();
        let sync = async |choice: Option<CatalogueDecision>| {
            let b = local
                .catalogue_batch(&login, choice.as_ref())
                .await
                .unwrap();
            let reply = server.exchange_catalogue(&b).await.unwrap();
            local
                .accept_catalogue(&login, &b, &reply, choice.as_ref())
                .await
                .unwrap()
        };
        let conflict = sync(None).await.conflicts.remove(0);
        assert_eq!(conflict.local, away);
        assert_eq!(conflict.remote, other);
        assert_eq!(
            server.catalogue_points().await.unwrap(),
            vec![other.clone()]
        );
        server
            .exchange_catalogue(&batch(vec![at(900000)], vec![other]))
            .await
            .unwrap();
        let updated = sync(Some(CatalogueDecision {
            conflict,
            keep_local: true,
        }))
        .await
        .conflicts
        .remove(0);
        assert_eq!(updated.remote.position_ms, 900000);
        assert!(
            sync(Some(CatalogueDecision {
                conflict: updated,
                keep_local: true
            }))
            .await
            .conflicts
            .is_empty()
        );
        assert_eq!(server.catalogue_points().await.unwrap(), vec![away.clone()]);
        local
            .exchange_catalogue(&batch(vec![at(50000)], vec![away.clone()]))
            .await
            .unwrap();
        server
            .exchange_catalogue(&batch(vec![at(0)], vec![away]))
            .await
            .unwrap();
        let conflict = sync(None).await.conflicts.remove(0);
        assert_eq!(
            sync(Some(CatalogueDecision {
                conflict,
                keep_local: false
            }))
            .await
            .changed,
            1
        );
        assert!(local.catalogue_points().await.unwrap()[0].completed);
        assert!(sync(None).await.conflicts.is_empty());
    }
}
