use kinora_core::{AppPaths, AppSettings};
use kinora_db::Database;
use tokio::sync::RwLock;

/// Shared application state, managed by Tauri.
pub struct AppState {
    pub paths: AppPaths,
    pub db: Database,
    pub settings: RwLock<AppSettings>,
}

impl AppState {
    pub async fn initialise(paths: AppPaths) -> Result<Self, Box<dyn std::error::Error>> {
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
        })
    }

    pub async fn shutdown(&self) {
        self.db.close().await;
        tracing::info!("Kinora stopped");
    }
}
