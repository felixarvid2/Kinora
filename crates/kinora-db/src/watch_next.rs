//! Eligible local videos for the TV launcher. Do not select file paths,
//! network URLs, queue labels or episode plots.

use crate::{Database, DbResult};

#[derive(sqlx::FromRow, Debug)]
pub struct TvVideo {
    pub id: i64,
    pub file: Option<i64>,
    pub title: String,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub duration: i64,
    pub position: i64,
    pub engaged: i64,
    pub added: i64,
}

impl Database {
    pub async fn tv_videos(&self) -> DbResult<Vec<TvVideo>> {
        let mut rows = sqlx::query_as::<_, TvVideo>(
            "SELECT i.id, f.id AS file, COALESCE(show.title,i.title) AS title,
               i.season_number AS season, i.episode_number AS episode,
               COALESCE(p.duration_ms,f.duration_ms,i.runtime_ms,0) AS duration,
               p.position_ms AS position, p.updated_at AS engaged, i.added_at AS added
             FROM playback_positions p
             JOIN media_files f ON f.id=p.file_id AND f.missing_since IS NULL
             JOIN media_item_files m ON m.file_id=f.id
             JOIN media_items i ON i.id=m.item_id
             LEFT JOIN media_items season ON i.kind='episode' AND season.id=i.parent_id
             LEFT JOIN media_items show ON show.id=season.parent_id
             WHERE p.user_id=? AND p.position_ms>0 AND i.kind IN ('movie','episode')
             ORDER BY p.updated_at DESC, i.id LIMIT 48",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;

        // Use the same episode order as Home. Don't publish the next episode
        // just because someone manually ticked off a season.
        let mut upcoming = sqlx::query_as::<_, TvVideo>(
            "WITH last AS (
              SELECT s.parent_id AS series, e.season_number AS sn,
                COALESCE(e.episode_number_end,e.episode_number) AS en,
                COALESCE(h.ended_at,h.started_at) AS stamp,
                ROW_NUMBER() OVER (PARTITION BY s.parent_id ORDER BY h.id DESC) AS rank
              FROM watch_history h
              JOIN media_items e ON e.id=h.item_id AND e.kind='episode'
              JOIN media_items s ON e.parent_id=s.id
              WHERE h.user_id=?1 AND h.completed=1 AND h.position_ms>120000
            ), continuing AS (
              SELECT l.series, l.stamp, (
                SELECT i.id FROM media_items s JOIN media_items i ON i.parent_id=s.id
                WHERE s.parent_id=l.series AND s.kind='season' AND i.kind='episode'
                 AND (i.season_number,i.episode_number) > (l.sn,l.en)
                 AND NOT EXISTS (SELECT 1 FROM user_item_data u
                   WHERE u.item_id=i.id AND u.user_id=?1 AND u.watched=1)
                 AND EXISTS (SELECT 1 FROM media_item_files m JOIN media_files f ON f.id=m.file_id
                   WHERE m.item_id=i.id AND f.missing_since IS NULL)
                 ORDER BY i.season_number,i.episode_number,i.id LIMIT 1
              ) AS episode FROM last l WHERE rank=1 ORDER BY l.stamp DESC LIMIT 24
            )
            SELECT i.id, NULL AS file, show.title, i.season_number AS season,
              i.episode_number AS episode, COALESCE(i.runtime_ms,0) AS duration, 0 AS position,
              c.stamp AS engaged, i.added_at AS added
            FROM continuing c JOIN media_items i ON i.id=c.episode
            JOIN media_items show ON show.id=c.series",
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        rows.append(&mut upcoming);
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Database, PositionUpdate};

    #[tokio::test]
    async fn tv_resume_uses_the_same_file_then_moves_to_the_following_episode() {
        let db = Database::open_in_memory().await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO libraries(id,name,kind,created_at,updated_at) VALUES (9,'Shows','tv',1,1);
             INSERT INTO media_items(id,library_id,kind,title,sort_title,parent_id,season_number,episode_number,added_at,updated_at) VALUES
                (1,9,'show','Islands','islands',NULL,NULL,NULL,1,1),
                (2,9,'season','One','one',1,1,NULL,1,1),
                (3,9,'episode','Secret','secret',2,1,1,1,1),
                (4,9,'episode','Surprise','surprise',2,1,2,1,1);
             INSERT INTO media_files(id,library_id,path,size_bytes,modified_at,kind,duration_ms,added_at) VALUES
                (5,9,'/private/one.mp4',2,2,'video',3600000,1),
                (6,9,'/private/two.mp4',2,2,'video',3600000,1);
             INSERT INTO media_item_files(item_id,file_id) VALUES(3,5),(4,6);"
        ).execute(db.pool()).await.unwrap();
        let location = "/private/one.mp4";
        let history = db.start_history(location, None).await.unwrap();
        db.save_position(&PositionUpdate {
            location,
            position_ms: 1_740_000,
            ..Default::default()
        })
        .await
        .unwrap();
        let rows = db.tv_videos().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].file, rows[0].position), (Some(5), 1_740_000));
        assert_eq!(rows[0].title, "Islands");
        db.clear_position(location).await.unwrap();
        db.finish_history(history, 3_600_000, Some(3_600_000), true, None)
            .await
            .unwrap();
        let rows = db.tv_videos().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].file, rows[0].episode), (None, Some(2)));
        db.set_watched(4, true).await.unwrap();
        assert!(db.tv_videos().await.unwrap().is_empty());
    }
}
