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

/// Whether a restore waits for the next start, and where the database
/// before the last restore was kept.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreStatus {
    pending: bool,
    previous_kept_at: Option<String>,
}

#[tauri::command]
pub fn restore_status(state: State<'_, AppState>) -> RestoreStatus {
    RestoreStatus {
        pending: kinora_db::pending_restore_path(&state.paths.database()).exists(),
        previous_kept_at: state.restored.as_ref().map(|p| p.display().to_string()),
    }
}

/// Check a backup and stage it to replace the library at the next start.
/// Returns the backup's schema version.
#[tauri::command]
pub async fn restore_database(state: State<'_, AppState>, path: String) -> CommandResult<i64> {
    let schema =
        kinora_db::Database::stage_restore(std::path::Path::new(&path), &state.paths.database())
            .await?;
    tracing::info!(%path, schema, "backup staged; it replaces the library at the next start");
    Ok(schema)
}

#[tauri::command]
pub async fn cancel_restore(state: State<'_, AppState>) -> CommandResult<bool> {
    Ok(kinora_db::Database::cancel_restore(&state.paths.database()).await?)
}

/// Quit and start again (to finish a restore).
#[tauri::command]
pub fn restart_app(app: tauri::AppHandle) {
    app.restart();
}

/// Write the whole watch history to `destination`: JSON when it ends in
/// `.json`, CSV otherwise. Returns the number of entries.
#[tauri::command]
pub async fn export_history(
    state: State<'_, AppState>,
    destination: String,
) -> CommandResult<usize> {
    let entries = state.db.all_history().await?;
    let text = if destination.to_ascii_lowercase().ends_with(".json") {
        serde_json::to_string_pretty(&entries).map_err(|e| CommandError::Internal(e.to_string()))?
    } else {
        history_csv(&entries)
    };
    tokio::fs::write(&destination, text)
        .await
        .map_err(|e| CommandError::Invalid(format!("cannot write {destination}: {e}")))?;
    Ok(entries.len())
}

/// Seconds since 1970 as an RFC 3339 UTC time.
fn utc(secs: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(secs)
        .ok()
        .and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

fn csv_field(s: &str) -> String {
    // Quote every text field; a leading =, +, - or @ is prefixed so a
    // spreadsheet does not run it as a formula.
    let s = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub fn history_csv(entries: &[kinora_db::HistoryEntry]) -> String {
    let mut out = String::from(
        "started,ended,title,location,position_seconds,duration_seconds,completed\r\n",
    );
    for e in entries {
        let secs = |ms: Option<i64>| {
            ms.map(|m| format!("{:.1}", m as f64 / 1000.0))
                .unwrap_or_default()
        };
        out.push_str(&format!(
            "{},{},{},{},{},{},{}\r\n",
            utc(e.started_at),
            e.ended_at.map(utc).unwrap_or_default(),
            csv_field(e.title.as_deref().unwrap_or("")),
            csv_field(&e.location),
            secs(e.position_ms),
            secs(e.duration_ms),
            e.completed,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_exports_as_safe_csv() {
        let e = kinora_db::HistoryEntry {
            id: 1,
            location: "/films/Heat, \"1995\".mkv".into(),
            title: Some("=HYPERLINK(\"x\")".into()),
            file_id: None,
            item_id: None,
            started_at: 1_700_000_000,
            ended_at: Some(1_700_000_600),
            position_ms: Some(600_000),
            duration_ms: None,
            completed: false,
        };
        let csv = history_csv(&[e]);
        let mut lines = csv.split("\r\n");
        assert_eq!(
            lines.next().unwrap(),
            "started,ended,title,location,position_seconds,duration_seconds,completed"
        );
        assert_eq!(
            lines.next().unwrap(),
            "2023-11-14T22:13:20Z,2023-11-14T22:23:20Z,\"'=HYPERLINK(\"\"x\"\")\",\"/films/Heat, \"\"1995\"\".mkv\",600.0,,false"
        );
    }
}
