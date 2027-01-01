//! SQLite storage for Kinora.
//!
//! [`Database`] owns a connection pool and exposes typed operations grouped by
//! area (settings, libraries, playback, ...). Schema changes are embedded
//! migrations in `migrations/`, applied automatically on open.

mod backup;
mod browse;
mod catalogue_sync;
mod catalogue_versions;
pub use catalogue_versions::CatalogueVersion;
mod downloads;
mod error;
pub mod handoff;
mod libraries;
mod lists;
mod media;
mod metadata;
mod models;
mod network;
mod organise;
mod people;
mod playback;
pub use catalogue_sync::{
    CatalogueBatch, CatalogueConflict, CatalogueDecision, CataloguePoint, CatalogueResult,
    legacy_points, portable_catalogue_key,
};
mod plugins;
mod profile_sync;
pub use profile_sync::{
    ProfileBatch, ProfileEntry, ProfileReply, ProfileTrack, ProfileValue, catalogue_root,
    portable_title, valid_title,
};
#[cfg(test)]
mod query_plans;
mod queue;
mod remote;
mod saved_streams;
mod search;
mod settings;
mod stream_titles;
mod users;
mod watch_lists;
pub use watch_lists::{Watch, WatchTitle};
mod watch_next;
pub use watch_next::TvVideo;

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};

pub use backup::pending_restore_path;
pub use browse::{
    Credit, ExternalId, FileDetail, FileRow, ItemDetail, ItemEdit, ItemQuery, ItemRef, ItemSort,
    ItemSummary,
};
pub use downloads::{Download, NewDownload};
pub use error::{DbError, DbResult};
pub use lists::{
    CollectionSummary, LocationEntry, PlaylistEntry, PlaylistSummary, SMART_LIMIT, parse_rules,
};
pub use media::{
    ArtworkSource, FileRecord, ItemPlacement, KnownFile, StreamRecord, SubtitleRecord, sort_title,
};
pub use metadata::{
    CreditInput, ItemMetadata, MatchTarget, NumberedChild, ProviderCollection, SelectedArtwork,
};
pub use models::*;
pub use network::NetworkSource;
pub use people::{PersonCredit, PersonDetail};
pub use playback::{PositionUpdate, StreamReplay};
pub use plugins::InstalledPlugin;
pub use queue::QueueRow;
pub use remote::RemoteServer;
pub use saved_streams::SavedStream;
pub use search::{SearchCount, SearchQuery, SearchResults};
pub use stream_titles::{StreamActivity, StreamCatalogueEntry, StreamProgress, StreamTitle};
pub use users::{SESSION_IDLE_SECS, SignIn, User};

/// The local user that exists in every database.
pub const LOCAL_USER_ID: i64 = 1;

/// `ORDER BY` terms that pick the file to play for an item (`m` is
/// `media_item_files`, `f` is `media_files`): the user's chosen version,
/// then the highest resolution, then the largest file.
pub(crate) fn best_file_order(user_id: i64) -> String {
    format!(
        "COALESCE(f.id = (SELECT u.preferred_file_id FROM user_item_data u WHERE u.item_id = m.item_id AND u.user_id = {user_id}), 0) DESC, COALESCE(f.height, 0) DESC, f.size_bytes DESC"
    )
}

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Handle to the library database. Cheap to clone.
///
/// Per-user state (watched flags, resume points, history, playlists,
/// favourites, chosen versions) is read and written for the handle's user:
/// the local user unless the handle came from [`Database::for_user`].
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
    user_id: i64,
    /// Amortise provider-cache maintenance across scans and user handles.
    cache_bytes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Database {
    /// Open (creating if needed) the database at `path` and apply migrations.
    pub async fn open(path: &Path) -> DbResult<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await?;
        Self::from_pool(pool).await
    }

    /// A private in-memory database, for tests.
    pub async fn open_in_memory() -> DbResult<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        // One connection: every in-memory connection would be its own database.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;
        Self::from_pool(pool).await
    }

    async fn from_pool(pool: SqlitePool) -> DbResult<Self> {
        MIGRATOR.run(&pool).await?;
        tracing::debug!("database migrations applied");
        Ok(Self {
            pool,
            user_id: LOCAL_USER_ID,
            cache_bytes: Default::default(),
        })
    }

    /// The same database, acting for user `user_id` (a media server
    /// account). Shares the connection pool.
    pub fn for_user(&self, user_id: i64) -> Self {
        Self {
            pool: self.pool.clone(),
            user_id,
            cache_bytes: self.cache_bytes.clone(),
        }
    }

    /// The user this handle reads and writes per-user state for.
    pub fn user_id(&self) -> i64 {
        self.user_id
    }

    /// Begin a transaction that will write. `BEGIN IMMEDIATE` takes the write
    /// lock up front, so concurrent writers wait (up to the busy timeout)
    /// instead of failing with "database is locked" when a deferred read
    /// transaction tries to upgrade after another connection has written.
    pub(crate) async fn write_tx(&self) -> DbResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    /// The underlying pool, for crates that need queries this crate does not offer.
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Latest applied schema version.
    pub async fn schema_version(&self) -> DbResult<i64> {
        let v: Option<i64> =
            sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations WHERE success = 1")
                .fetch_one(&self.pool)
                .await?;
        Ok(v.unwrap_or(0))
    }

    /// Close every connection, waiting for them to finish.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

/// Current time as Unix seconds.
pub(crate) fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The newest embedded migration.
    pub(crate) fn latest_schema() -> i64 {
        crate::MIGRATOR.iter().map(|m| m.version).max().unwrap()
    }

    #[tokio::test]
    async fn migrations_apply_on_fresh_database() {
        let db = Database::open_in_memory().await.unwrap();
        assert_eq!(db.schema_version().await.unwrap(), latest_schema());
        let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(users, 1);
    }

    #[tokio::test]
    async fn opens_file_database_twice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.db");
        Database::open(&path).await.unwrap().close().await;
        let db = Database::open(&path).await.unwrap();
        assert_eq!(db.schema_version().await.unwrap(), latest_schema());
    }

    #[tokio::test]
    async fn full_text_search_is_available() {
        let db = Database::open_in_memory().await.unwrap();
        let lib = db
            .create_library("Movies", kinora_core::LibraryKind::Movies)
            .await
            .unwrap();
        sqlx::query("INSERT INTO media_items (library_id, kind, title, sort_title, overview, added_at, updated_at) VALUES (?, 'movie', 'Amélie', 'amelie', 'A Parisian waitress', 0, 0)")
            .bind(lib.id)
            .execute(db.pool())
            .await
            .unwrap();
        let hits: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM media_items_fts WHERE media_items_fts MATCH 'amelie'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(hits, 1, "diacritics are folded");
    }

    #[test]
    fn folds_the_letters_the_tokenizer_keeps() {
        assert_eq!(crate::browse::fold("Søren"), "Soren");
        assert_eq!(crate::browse::fold("Ærøskøbing"), "Aeroskobing");
        assert_eq!(crate::browse::fold("Straße"), "Strasse");
        assert_eq!(crate::browse::fold("STRAẞE"), "STRASSE");
        assert_eq!(crate::browse::fold("Þingvellir"), "Thingvellir");
        assert_eq!(crate::browse::fold("Đakovo"), "Dakovo");
        assert_eq!(crate::browse::fold("Łódź"), "Lódź");
        assert_eq!(crate::browse::fold("Ħal Saflieni"), "Hal Saflieni");
        assert_eq!(crate::browse::fold("Kılıç"), "Kiliç");
        assert_eq!(crate::browse::fold("Œuvre"), "Oeuvre");
        assert_eq!(
            crate::browse::fold("æœøßþðđłħı ÆŒØẞÞÐĐŁĦ"),
            "aeoeossthddlhi AeOeOSSThDDLH"
        );
        assert_eq!(crate::browse::fold("Amélie"), "Amélie");
    }

    #[test]
    fn a_query_term_is_folded_and_quoted_as_a_prefix_query() {
        assert_eq!(
            crate::browse::fts_query("Søren stra"),
            Some("\"Soren\"* \"stra\"*".into())
        );
        assert_eq!(crate::browse::fts_query(" ÆØ "), Some("\"AeO\"*".into()));
        assert_eq!(crate::browse::fts_query(" ;\" "), None);
        assert_eq!(
            crate::browse::fts_query("\"; DROP"),
            Some("\"DROP\"*".into())
        );
    }
}
