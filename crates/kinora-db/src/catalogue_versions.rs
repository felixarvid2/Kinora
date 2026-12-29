//! Resolve a catalogue episode to library files at selection time. File
//! IDs, filenames and paths are local hints, never part of profile sync.
use crate::{Database, DbError, DbResult, catalogue_root, portable_catalogue_key};
use serde::Serialize;

#[derive(sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueVersion {
    pub file_id: i64,
    pub item_id: i64,
    pub title: String,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    #[serde(skip)]
    path: String,
}

fn normal(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Database {
    pub async fn catalogue_versions(&self, key: &str) -> DbResult<Vec<CatalogueVersion>> {
        if !portable_catalogue_key(key) {
            return Ok(Vec::new());
        }
        let root = catalogue_root(key);
        let id = root.rsplit('/').next().unwrap();
        let kind = if root == key { "movie" } else { "show" };
        let (season, episode) = if kind == "show" {
            let mut numbers = key.rsplit('/');
            let episode = numbers.next().and_then(|n| n.parse::<i64>().ok());
            let season = numbers.next().and_then(|n| n.parse::<i64>().ok());
            (season, episode)
        } else {
            (None, None)
        };
        let mut ids: Vec<i64> = sqlx::query_scalar(
            "SELECT m.id FROM external_ids e JOIN media_items m ON m.id=e.item_id
            WHERE e.provider='imdb' AND e.external_id=? AND m.kind=?",
        )
        .bind(id)
        .bind(kind)
        .fetch_all(&self.pool)
        .await?;
        if ids.is_empty() {
            let metadata:Option<(String,Option<i64>)>=sqlx::query_as(
                "SELECT title,year FROM stream_catalogue WHERE user_id=?1 AND location=?2
                UNION ALL SELECT title,year FROM saved_stream_titles WHERE user_id=?1 AND location=?2 LIMIT 1")
                .bind(self.user_id).bind(root).fetch_optional(&self.pool).await?;
            let Some((title, Some(year))) = metadata else {
                return Ok(vec![]);
            };
            let candidates: Vec<(i64, String, Option<String>)> = sqlx::query_as(
                "SELECT m.id,m.title,e.external_id FROM media_items m
                 LEFT JOIN external_ids e ON m.id=e.item_id AND e.provider='imdb'
                 WHERE m.kind=? AND m.year=?",
            )
            .bind(kind)
            .bind(year)
            .fetch_all(&self.pool)
            .await?;
            let title = normal(&title);
            ids = candidates
                .into_iter()
                .filter(|(_, name, imdb)| {
                    normal(name) == title && (!id.starts_with("tt") || imdb.is_none())
                })
                .map(|(id, _, _)| id)
                .collect();
            if ids.len() != 1 {
                return Ok(vec![]);
            }
        }
        let mut files = Vec::new();
        for top in ids {
            let versions:Vec<CatalogueVersion>=sqlx::query_as(
                "SELECT f.id AS file_id,i.id AS item_id,i.title,f.path,f.height,f.duration_ms
                 FROM media_items i JOIN media_item_files m ON m.item_id=i.id
                 JOIN media_files f ON f.id=m.file_id LEFT JOIN media_items parent ON parent.id=i.parent_id
                 WHERE f.missing_since IS NULL AND f.kind='video' AND (
                    (?2 IS NULL AND i.id=?1 AND i.kind='movie') OR
                    (i.kind='episode' AND (i.parent_id=?1 OR (parent.kind='season' AND parent.parent_id=?1))
                     AND COALESCE(i.season_number,parent.season_number)=?2 AND i.episode_number=?3))
                 ORDER BY f.height DESC,f.size_bytes DESC,f.id")
                .bind(top).bind(season).bind(episode).fetch_all(&self.pool).await?;
            for mut file in versions {
                let path = std::path::Path::new(&file.path);
                if !path.is_absolute() || kinora_core::remote::is_remote(&file.path) {
                    continue;
                }
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    file.title = name.into();
                }
                files.push(file);
            }
        }
        Ok(files)
    }

    /// Recheck membership so stale UI state or a different episode can
    /// never provide a path. Seed an existing file checkpoint only once.
    pub async fn catalogue_version_file(&self, key: &str, file_id: i64) -> DbResult<String> {
        let version = self
            .catalogue_versions(key)
            .await?
            .into_iter()
            .find(|f| f.file_id == file_id)
            .ok_or_else(|| {
                DbError::Invalid(
                    "This version is no longer available for the selected episode".into(),
                )
            })?;
        sqlx::query("INSERT OR IGNORE INTO playback_positions(user_id,location,position_ms,duration_ms,updated_at)
            SELECT user_id,?2,position_ms,duration_ms,updated_at FROM playback_positions
            WHERE user_id=?1 AND location=?3 AND position_ms>0
                AND NOT EXISTS (SELECT 1 FROM catalogue_events WHERE user_id=?1 AND location=?2)")
            .bind(self.user_id).bind(key).bind(&version.path).execute(&self.pool).await?;
        Ok(version.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn match_episode_and_keep_distinct_cuts_without_exposing_a_path() {
        let db = Database::open_in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO libraries(id,name,kind,created_at,updated_at) VALUES (10,'TV','tv',1,1);
          INSERT INTO media_items(id,library_id,kind,parent_id,title,sort_title,year,season_number,episode_number,added_at,updated_at) VALUES
          (1,10,'show',NULL,'Winter','winter',2025,NULL,NULL,1,1),
          (2,10,'season',1,'Season','season',NULL,1,NULL,1,1),
          (3,10,'episode',2,'Night','night',NULL,1,2,1,1);
          INSERT INTO external_ids VALUES(1,'imdb','tt1234567');")
          .execute(db.pool()).await.unwrap();
        // Exercise native absolute paths on Windows as well as Unix.
        let dir = tempfile::Builder::new()
            .prefix("kinora-private-")
            .tempdir()
            .unwrap();
        let file = |name| {
            let path = dir.path().join(name);
            std::fs::write(&path, []).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let regular = file("regular.mkv");
        let extended = file("extended.mkv");
        sqlx::query("INSERT INTO media_files(id,library_id,path,size_bytes,modified_at,kind,duration_ms,added_at) VALUES
          (12,10,?,100,1,'video',3600000,1),
          (13,10,?,200,1,'video',4000000,1)")
          .bind(&regular).bind(&extended).execute(db.pool()).await.unwrap();
        sqlx::query("INSERT INTO media_item_files VALUES (3,12),(3,13)")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO playback_positions(user_id,location,position_ms,duration_ms,updated_at)
          VALUES (1,?,1740000,3600000,1)",
        )
        .bind(&regular)
        .execute(db.pool())
        .await
        .unwrap();
        let root = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
        let key = format!("{root}/1/2");
        let files = db.catalogue_versions(&key).await.unwrap();
        assert_eq!(files.len(), 2);
        assert_ne!(files[0].duration_ms, files[1].duration_ms);
        assert!(
            !serde_json::to_string(&files)
                .unwrap()
                .contains("kinora-private-")
        );
        assert!(
            db.catalogue_version_file(&format!("{root}/1/3"), 12)
                .await
                .is_err()
        );
        assert!(db.catalogue_version_file(&key, 99).await.is_err());
        assert_eq!(db.catalogue_version_file(&key, 12).await.unwrap(), regular);
        assert_eq!(
            db.get_position(&key).await.unwrap().unwrap().position_ms,
            1740000
        );
        db.set_stream_watched(root, &[(1, 2)], false).await.unwrap();
        db.catalogue_version_file(&key, 12).await.unwrap();
        assert!(
            db.get_position(&key)
                .await
                .unwrap()
                .is_none_or(|p| p.position_ms == 0)
        );
        db.set_stream_title(
            &crate::StreamTitle {
                location: root.to_owned(),
                title: "Winter".into(),
                year: Some(2025),
                poster: None,
            },
            true,
        )
        .await
        .unwrap();
        sqlx::query("UPDATE external_ids SET external_id='tt3333333'")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(db.catalogue_versions(&key).await.unwrap().is_empty());
        sqlx::query("DELETE FROM external_ids")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(db.catalogue_versions(&key).await.unwrap().len(), 2);
        sqlx::query("INSERT INTO media_items(library_id,kind,title,sort_title,year,added_at,updated_at) VALUES(10,'show','Winter','winter',2025,1,1)").execute(db.pool()).await.unwrap();
        assert!(db.catalogue_versions(&key).await.unwrap().is_empty());
    }
}
