use serde::Serialize;
use tauri::State;

use crate::{AppState, CommandError, CommandResult};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
    data_dir: String,
    schema_version: i64,
    os: &'static str,
    arch: &'static str,
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> CommandResult<AppInfo> {
    Ok(AppInfo {
        name: kinora_core::APP_NAME,
        version: kinora_core::APP_VERSION,
        data_dir: state.paths.root().display().to_string(),
        schema_version: state.db.schema_version().await?,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    })
}

/// Back up the library database. Without a destination the backup goes to
/// the backups folder with a timestamped name. Returns the written path.
#[tauri::command]
pub async fn backup_database(
    state: State<'_, AppState>,
    destination: Option<String>,
) -> CommandResult<String> {
    let dest = match destination {
        Some(d) => std::path::PathBuf::from(d),
        None => {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| CommandError::Internal(e.to_string()))?
                .as_secs();
            state.paths.backups().join(format!("library-{stamp}.db"))
        }
    };
    state.db.backup_to(&dest).await?;
    // Re-open the copy read-only and check it before reporting success.
    let schema = kinora_db::Database::verify_backup(&dest).await?;
    tracing::info!(path = %dest.display(), schema, "database backed up and verified");
    Ok(dest.display().to_string())
}
