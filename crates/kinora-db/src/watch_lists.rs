//! A snapshot used when a person explicitly compares one movie
//! or season with a watch-list provider. No file paths or playback URLs.
use crate::{Database, DbError, DbResult, now, portable_title, valid_title};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Item(i64),
    Stream(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    source: Source,
    pub when: Option<i64>,
    pub started: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchTitle {
    #[serde(skip)]
    user: i64,
    pub key: String,
    pub title: String,
    pub year: Option<i64>,
    pub season: Option<u32>,
    pub library: bool,
    pub imdb: Option<String>,
    #[serde(skip)]
    pub episodes: BTreeMap<u32, Watch>,
}

fn imdb(s: &str) -> bool {
    s.strip_prefix("tt")
        .is_some_and(|id| (5..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(sqlx::FromRow)]
struct Local {
    id: i64,
    parent: i64,
    title: String,
    year: Option<i64>,
    season: Option<u32>,
    number: u32,
    imdb: Option<String>,
    watched: bool,
    stamp: i64,
    started: bool,
}

#[derive(sqlx::FromRow)]
struct Catalogue {
    location: String,
    title: String,
    year: Option<i64>,
    #[sqlx(json)]
    episodes: Vec<(u32, u32)>,
}

fn changed() -> DbError {
    DbError::Invalid("watch_changed".into())
}

impl Database {
    pub async fn watch_titles(&self) -> DbResult<Vec<WatchTitle>> {
        // Skip multi-episode files. A progress count cannot safely describe
        // which parts of such a file a viewer actually watched.
        let local: Vec<Local> = sqlx::query_as(
            "SELECT i.id, t.id AS parent,t.title,t.year,i.season_number AS season,
             COALESCE(i.episode_number,1) AS number,e.external_id AS imdb,
             COALESCE(u.watched,0) AS watched,COALESCE(u.last_played_at,0) AS stamp,
             EXISTS(SELECT 1 FROM media_item_files m JOIN playback_positions p ON p.file_id=m.file_id
                WHERE m.item_id=i.id AND p.user_id=?1 AND p.position_ms>0) AS started
             FROM media_items i
             LEFT JOIN media_items s ON s.id=i.parent_id
             JOIN media_items t ON t.id=CASE WHEN i.kind='movie' THEN i.id ELSE s.parent_id END
             LEFT JOIN external_ids e ON e.item_id=t.id AND e.provider='imdb'
             LEFT JOIN user_item_data u ON u.item_id=i.id AND u.user_id=?1
             WHERE i.kind='movie' OR (i.kind='episode' AND t.kind='show'
               AND i.season_number BETWEEN 1 AND 999 AND i.episode_number BETWEEN 1 AND 9999
               AND (i.episode_number_end IS NULL OR i.episode_number_end=i.episode_number))"
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        let mut books: BTreeMap<String, WatchTitle> = BTreeMap::new();
        let mut ambiguous = HashSet::new();
        for row in local {
            let key = format!("item/{}/{}", row.parent, row.season.unwrap_or(0));
            let title = books.entry(key.clone()).or_insert_with(|| WatchTitle {
                user: self.user_id,
                key: key.clone(),
                title: row.title,
                year: row.year,
                season: row.season,
                library: true,
                imdb: row.imdb.filter(|id| imdb(id)),
                episodes: BTreeMap::new(),
            });
            if title
                .episodes
                .insert(
                    row.number,
                    Watch {
                        source: Source::Item(row.id),
                        when: row.watched.then_some(row.stamp),
                        started: row.started,
                    },
                )
                .is_some()
            {
                ambiguous.insert(key);
            }
        }
        let mut catalogue: Vec<Catalogue> = sqlx::query_as(
            "SELECT location,title,year,episodes FROM stream_catalogue WHERE user_id=?1
             UNION ALL SELECT location,title,year,'[]' FROM saved_stream_titles
             WHERE user_id=?1 AND location LIKE '%/movie/%' AND NOT EXISTS
               (SELECT 1 FROM stream_catalogue c WHERE c.user_id=?1 AND c.location=saved_stream_titles.location)"
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        let activity: Vec<(String, Option<i64>, bool)> = sqlx::query_as(
            "SELECT location,MAX(CASE WHEN completed THEN updated_at END),MAX(position_ms>0)
             FROM catalogue_events WHERE user_id=? AND location GLOB 'kinora-stream://v1/org.kinora.open-streams/*'
             GROUP BY location"
        )
        .bind(self.user_id)
        .fetch_all(&self.pool)
        .await?;
        let mut progress = HashMap::new();
        // Keep older plays that predate the catalogue cache. Only a public,
        // known episode or film is eligible for import.
        let mut legacy: HashMap<String, Catalogue> = HashMap::new();
        for (location, when, started) in activity {
            if !crate::portable_catalogue_key(&location) {
                continue;
            }
            let root = crate::catalogue_root(&location);
            let name = root.rsplit('/').next().unwrap_or_default();
            if imdb(name) && when.is_some() {
                let item = legacy.entry(root.to_owned()).or_insert_with(|| Catalogue {
                    location: root.to_owned(),
                    title: name.to_owned(),
                    year: None,
                    episodes: vec![],
                });
                if let Some((season, number)) = location
                    .get(root.len() + 1..)
                    .and_then(|tail| tail.split_once('/'))
                    && let (Ok(s), Ok(n)) = (season.parse(), number.parse())
                {
                    item.episodes.push((s, n));
                }
            }
            progress.insert(location, (when, started));
        }
        catalogue.extend(legacy.into_values());
        for item in catalogue {
            let root = &item.location;
            if !portable_title(root) || !valid_title(&item.title) {
                continue;
            }
            let movie = root.contains("/movie/");
            let id = root
                .rsplit('/')
                .next()
                .filter(|id| imdb(id))
                .map(String::from);
            let episodes = if movie { vec![(0, 1)] } else { item.episodes };
            for (season, number) in episodes {
                if (!movie && !(1..=999).contains(&season)) || !(1..=9999).contains(&number) {
                    continue;
                }
                let key = format!("{root}/{season}");
                let title = books.entry(key.clone()).or_insert_with(|| WatchTitle {
                    user: self.user_id,
                    key,
                    title: item.title.clone(),
                    year: item.year,
                    season: (!movie).then_some(season),
                    library: false,
                    imdb: id.clone(),
                    episodes: BTreeMap::new(),
                });
                let location = if movie {
                    root.clone()
                } else {
                    format!("{root}/{season}/{number}")
                };
                let (when, started) = progress.get(&location).copied().unwrap_or_default();
                title.episodes.insert(
                    number,
                    Watch {
                        source: Source::Stream(location),
                        when,
                        started,
                    },
                );
            }
        }
        let mut rows: Vec<_> = books
            .into_values()
            .filter(|b| !ambiguous.contains(&b.key))
            .collect();
        rows.sort_by_cached_key(|r| {
            (
                std::cmp::Reverse(r.episodes.values().filter_map(|e| e.when).max()),
                r.title.to_lowercase(),
                r.season,
            )
        });
        Ok(rows)
    }

    /// Only add missing completions. A late position update cancels the
    /// entire batch without deleting the user's resume position.
    pub async fn import_watches(&self, title: &WatchTitle, selected: &[u32]) -> DbResult<()> {
        if self.user_id != title.user || selected.is_empty() || selected.len() > 500 {
            return Err(changed());
        }
        let mut tx = self.write_tx().await?;
        let stamp = now();
        for number in selected {
            let entry = title
                .episodes
                .get(number)
                .filter(|e| !e.started && e.when.is_none())
                .ok_or_else(changed)?;
            match &entry.source {
                Source::Item(id) => {
                    let result = sqlx::query(
                        "INSERT INTO user_item_data(user_id,item_id,watched,play_count,last_played_at)
                        SELECT ?1,?2,1,1,?3 WHERE NOT EXISTS(
                          SELECT 1 FROM media_item_files m JOIN playback_positions p ON p.file_id=m.file_id
                          WHERE p.user_id=?1 AND m.item_id=?2 AND p.position_ms>0)
                        ON CONFLICT(user_id,item_id) DO UPDATE SET watched=1,play_count=MAX(play_count,1),
                          last_played_at=excluded.last_played_at WHERE watched=0"
                    )
                    .bind(self.user_id)
                    .bind(id)
                    .bind(stamp)
                    .execute(&mut *tx)
                    .await?;
                    if result.rows_affected() != 1 {
                        return Err(changed());
                    }
                }
                Source::Stream(location) => {
                    let result = sqlx::query(
                        "INSERT INTO watch_history (user_id,location,title,started_at,ended_at,completed)
                        SELECT ?1,?2,?3,?4,?4,1 WHERE NOT EXISTS (
                           SELECT 1 FROM catalogue_events WHERE user_id=?1 AND location=?2 AND (completed=1 OR position_ms>0))"
                    )
                    .bind(self.user_id)
                    .bind(location)
                    .bind(&title.title)
                    .bind(stamp)
                    .execute(&mut *tx)
                    .await?;
                    if result.rows_affected() != 1 {
                        return Err(changed());
                    }
                    sqlx::query(
                        "INSERT INTO catalogue_marks(user_id,location,mark,updated_at)
                         VALUES(?1,?2,3,?3) ON CONFLICT(user_id,location) DO UPDATE
                         SET mark=(mark/2+1)*2+1,updated_at=excluded.updated_at",
                    )
                    .bind(self.user_id)
                    .bind(location)
                    .bind(stamp)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PositionUpdate, StreamCatalogueEntry, StreamTitle};

    #[tokio::test]
    async fn concurrent_progress_protects_the_whole_selection() {
        let db = Database::open_in_memory().await.unwrap();
        let series = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567";
        for root in [series, "kinora-stream://v1/other/series/tt1234567"] {
            db.remember_stream_catalogue(&StreamCatalogueEntry {
                item: StreamTitle {
                    location: root.into(),
                    title: "Series".into(),
                    year: Some(2022),
                    poster: None,
                },
                episodes: vec![(0, 1), (1, 1), (1, 2), (2, 1)],
            })
            .await
            .unwrap();
        }
        let titles = db.watch_titles().await.unwrap();
        assert_eq!(titles.len(), 2);
        let s = &titles[0];
        assert_eq!(s.season, Some(1));
        assert_eq!(s.imdb.as_deref(), Some("tt1234567"));
        assert!(!serde_json::to_string(s).unwrap().contains("episodes"));
        let other = db.for_user(db.create_user("test", "hash", false).await.unwrap().id);
        assert!(other.watch_titles().await.unwrap().is_empty());
        assert!(other.import_watches(s, &[1]).await.is_err());
        db.save_position(&PositionUpdate {
            location: &format!("{series}/1/2"),
            position_ms: 1740000,
            duration_ms: Some(3200000),
            ..Default::default()
        })
        .await
        .unwrap();
        assert!(db.import_watches(s, &[1, 2]).await.is_err());
        let newer = &db.watch_titles().await.unwrap()[0];
        assert!(newer.episodes[&2].started);
        assert!(newer.episodes[&1].when.is_none());
        db.import_watches(s, &[1]).await.unwrap();
        assert!(db.import_watches(s, &[1]).await.is_err());
        let events = db.stream_progress(series).await.unwrap();
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .any(|e| e.watched && e.location.ends_with("/1/1"))
        );
        assert!(
            events
                .iter()
                .any(|e| !e.watched && e.position_ms == 1740000)
        );
        db.set_stream_watched(series, &[(1, 1)], false)
            .await
            .unwrap();
        assert!(
            db.watch_titles().await.unwrap()[0].episodes[&1]
                .when
                .is_none()
        );
    }

    #[tokio::test]
    async fn library_import_does_not_replace_other_preferences_or_repeat_a_play() {
        let db = Database::open_in_memory().await.unwrap();
        let library = db
            .create_library("Movies", kinora_core::LibraryKind::Movies)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO media_items(id,library_id,kind,title,sort_title,added_at,updated_at)
            VALUES (21,?,'movie','Movie','movie',1,1)",
        )
        .bind(library.id)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_item_data(user_id,item_id,favorite) VALUES(?,21,1)")
            .bind(db.user_id)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO external_ids(item_id,provider,external_id) VALUES(21,'imdb','tt1234567')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let title = &db.watch_titles().await.unwrap()[0];
        assert!(title.library && title.season.is_none() && title.imdb.is_some());
        db.import_watches(title, &[1]).await.unwrap();
        assert!(db.import_watches(title, &[1]).await.is_err());
        let data: (bool, bool, i64) = sqlx::query_as(
            "SELECT favorite,watched,play_count FROM user_item_data WHERE item_id=21 AND user_id=?",
        )
        .bind(db.user_id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(data, (true, true, 1));
        assert!(
            db.watch_titles().await.unwrap()[0].episodes[&1]
                .when
                .is_some()
        );
    }
}
