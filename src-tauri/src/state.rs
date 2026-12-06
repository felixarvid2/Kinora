use kinora_core::{AppPaths, AppSettings};
use kinora_db::Database;
use tokio::sync::RwLock;

/// Shared application state, managed by Tauri.
pub struct AppState {
    pub paths: AppPaths,
    pub db: Database,
    pub settings: RwLock<AppSettings>,
    /// Where the previous database was kept, when a backup was restored
    /// at this start.
    pub restored: Option<std::path::PathBuf>,
}

impl AppState {
    pub async fn initialise(paths: AppPaths) -> Result<Self, Box<dyn std::error::Error>> {
        // A backup the user chose to restore replaces the database now,
        // before anything has it open.
        let restored = match Database::apply_pending_restore(&paths.database(), &paths.backups())
            .await
        {
            Ok(kept) => {
                if let Some(k) = &kept {
                    tracing::info!(kept = %k.display(), "backup restored; the previous database was kept");
                }
                kept
            }
            Err(e) => {
                tracing::error!(error = %e, "the staged backup was not restored");
                None
            }
        };
        let db = Database::open(&paths.database()).await?;
        let settings = db.load_settings().await?;
        tracing::info!(
            schema = db.schema_version().await?,
            "library database ready"
        );
        Ok(Self {
            paths,
            db,
            settings: RwLock::new(settings),
            restored,
        })
    }

    pub async fn shutdown(&self) {
        self.db.close().await;
        tracing::info!("Kinora stopped");
    }
}
