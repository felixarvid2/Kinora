use kinora_core::LibraryKind;
use sqlx::Row;

use crate::{Database, DbError, DbResult, Library, LibraryFolder, now};

impl Database {
    pub async fn create_library(&self, name: &str, kind: LibraryKind) -> DbResult<Library> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("library name must not be empty".into()));
        }
        let ts = now();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO libraries (name, kind, position, created_at, updated_at)
             VALUES (?, ?, (SELECT COALESCE(MAX(position) + 1, 0) FROM libraries), ?, ?) RETURNING id",
        )
        .bind(name)
        .bind(kind.as_str())
        .bind(ts)
        .bind(ts)
        .fetch_one(&self.pool)
        .await?;
        self.get_library(id).await
    }

    pub async fn get_library(&self, id: i64) -> DbResult<Library> {
        self.list_libraries()
            .await?
            .into_iter()
            .find(|l| l.id == id)
            .ok_or_else(|| DbError::not_found("library", id))
    }

    /// All libraries in display order, each with its folders.
    pub async fn list_libraries(&self) -> DbResult<Vec<Library>> {
        let rows = sqlx::query(
            "SELECT id, name, kind, position, created_at FROM libraries ORDER BY position, id",
        )
        .fetch_all(&self.pool)
        .await?;
        let folders: Vec<LibraryFolder> = sqlx::query_as(
            "SELECT id, library_id, path, last_scanned_at FROM library_folders ORDER BY path",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                let id: i64 = row.get("id");
                let kind: String = row.get("kind");
                Ok(Library {
                    id,
                    name: row.get("name"),
                    kind: LibraryKind::parse(&kind)
                        .ok_or_else(|| DbError::Invalid(format!("unknown library kind {kind}")))?,
                    position: row.get("position"),
                    created_at: row.get("created_at"),
                    folders: folders
                        .iter()
                        .filter(|f| f.library_id == id)
                        .cloned()
                        .collect(),
                })
            })
            .collect()
    }

    pub async fn rename_library(&self, id: i64, name: &str) -> DbResult<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("library name must not be empty".into()));
        }
        let done = sqlx::query("UPDATE libraries SET name = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::not_found("library", id));
        }
        Ok(())
    }

    /// Delete a library and everything indexed in it, for every user. Most of
    /// it goes by cascade; resume points are keyed by location, and people
    /// and genres are shared, so those are removed here. The watch history is
    /// a log of what was played and stays, without its links to the items.
    /// Files on disk are never touched.
    pub async fn delete_library(&self, id: i64) -> DbResult<()> {
        let mut tx = self.write_tx().await?;
        sqlx::query(
            "DELETE FROM playback_positions WHERE location IN (SELECT path FROM media_files WHERE library_id = ?1)
                 OR file_id IN (SELECT id FROM media_files WHERE library_id = ?1)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        let done = sqlx::query("DELETE FROM libraries WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::not_found("library", id));
        }
        for unused in [
            "DELETE FROM people WHERE id NOT IN (SELECT person_id FROM credits)",
            "DELETE FROM genres WHERE id NOT IN (SELECT genre_id FROM item_genres)",
        ] {
            sqlx::query(unused).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn add_library_folder(&self, library_id: i64, path: &str) -> DbResult<LibraryFolder> {
        let path = path.trim();
        if path.is_empty() {
            return Err(DbError::Invalid("folder path must not be empty".into()));
        }
        let folder = sqlx::query_as(
            "INSERT INTO library_folders (library_id, path) VALUES (?, ?)
             RETURNING id, library_id, path, last_scanned_at",
        )
        .bind(library_id)
        .bind(path)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                DbError::Invalid(format!("{path} is already part of this library"))
            }
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => {
                DbError::not_found("library", library_id)
            }
            e => e.into(),
        })?;
        Ok(folder)
    }

    /// Remove a folder from its library. Its files go with it (by cascade);
    /// returns the library id so the caller can prune items left empty.
    pub async fn remove_library_folder(&self, folder_id: i64) -> DbResult<i64> {
        sqlx::query_scalar("DELETE FROM library_folders WHERE id = ? RETURNING library_id")
            .bind(folder_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| DbError::not_found("folder", folder_id))
    }

    pub async fn mark_folder_scanned(&self, folder_id: i64) -> DbResult<()> {
        sqlx::query("UPDATE library_folders SET last_scanned_at = ? WHERE id = ?")
            .bind(now())
            .bind(folder_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn library_crud() {
        let db = Database::open_in_memory().await.unwrap();
        let movies = db
            .create_library("Movies", LibraryKind::Movies)
            .await
            .unwrap();
        let tv = db.create_library("  TV  ", LibraryKind::Tv).await.unwrap();
        assert_eq!(tv.name, "TV");
        assert_eq!((movies.position, tv.position), (0, 1));

        let folder = db
            .add_library_folder(movies.id, "/media/movies")
            .await
            .unwrap();
        assert!(
            db.add_library_folder(movies.id, "/media/movies")
                .await
                .is_err(),
            "duplicate folder"
        );
        assert!(matches!(
            db.add_library_folder(999, "/x").await,
            Err(DbError::NotFound { .. })
        ));

        let libs = db.list_libraries().await.unwrap();
        assert_eq!(libs[0].folders, vec![folder.clone()]);

        db.rename_library(movies.id, "Films").await.unwrap();
        assert_eq!(db.get_library(movies.id).await.unwrap().name, "Films");

        db.remove_library_folder(folder.id).await.unwrap();
        db.delete_library(tv.id).await.unwrap();
        assert_eq!(db.list_libraries().await.unwrap().len(), 1);
        assert!(db.create_library(" ", LibraryKind::Other).await.is_err());
    }
}
