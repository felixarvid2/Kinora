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
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| CommandError::Internal(e.to_string()))?
        .as_secs();
    let ours = state.paths.backups().join(format!("library-{stamp}.db"));
    state.db.backup_to(&ours).await?;
    let dest = match destination {
        Some(d) => {
            // SQLite writes to our own folder only: memory cards and shared
            // storage do not have the locks it needs.
            let dest = std::path::PathBuf::from(d);
            let copied = tokio::fs::copy(&ours, &dest).await;
            let _ = tokio::fs::remove_file(&ours).await;
            copied.map_err(|e| {
                CommandError::Invalid(format!("cannot write {}: {e}", dest.display()))
            })?;
            dest
        }
        None => ours,
    };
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
    #[cfg(target_os = "android")]
    if crate::android::restart().is_ok() {
        return;
    }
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
        history_json(&entries).map_err(|e| CommandError::Internal(e.to_string()))?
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

/// The exported watch history as JSON, in the camelCase form the interface
/// uses. Read back by a script with any JSON reader.
pub fn history_json(entries: &[kinora_db::HistoryEntry]) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(entries)
}

/// Quote a CSV text field (RFC 4180: quoted, with `"` doubled). A value a
/// spreadsheet would run as a formula gets a leading apostrophe: one that
/// starts with `=`, `+`, `-` or `@`, also after spaces, and one that starts
/// with a tab or a line break, which spreadsheets strip before they look for
/// a formula. See TD-30.
fn csv_field(s: &str) -> String {
    let first = s.trim_start_matches(' ').chars().next();
    let dangerous = matches!(first, Some('=' | '+' | '-' | '@' | '\t' | '\r' | '\n'));
    let s = if dangerous {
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

    fn entry(location: &str, title: Option<&str>) -> kinora_db::HistoryEntry {
        kinora_db::HistoryEntry {
            id: 1,
            location: location.into(),
            title: title.map(str::to_string),
            file_id: None,
            item_id: None,
            started_at: 1_700_000_000,
            ended_at: Some(1_700_000_600),
            position_ms: Some(600_000),
            duration_ms: Some(7_200_000),
            completed: false,
        }
    }

    /// Read RFC 4180 rows back: quoted fields, doubled quotes, CRLF line ends.
    fn read_csv(text: &str) -> Vec<Vec<String>> {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut field = String::new();
        let mut quoted = false;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = !quoted,
                ',' if !quoted => row.push(std::mem::take(&mut field)),
                '\r' if !quoted && chars.peek() == Some(&'\n') => {
                    chars.next();
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                c => field.push(c),
            }
        }
        assert!(!quoted, "unbalanced quote in {text:?}");
        assert!(
            field.is_empty() && row.is_empty(),
            "row without CRLF: {text:?}"
        );
        rows
    }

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

    #[test]
    fn csv_keeps_commas_quotes_and_line_breaks_in_their_field() {
        let titles = [
            "Heat, 1995",
            "The \"Big\" Lebowski",
            "Line one\r\nLine two",
            "Line one\nLine two",
            "Örn äter 日本語",
            "  leading spaces",
            "",
        ];
        let entries: Vec<_> = titles
            .iter()
            .map(|t| entry("/films/A, \"B\".mkv", Some(t)))
            .collect();
        let rows = read_csv(&history_csv(&entries));
        assert_eq!(rows.len(), titles.len() + 1);
        assert_eq!(
            rows[0],
            [
                "started",
                "ended",
                "title",
                "location",
                "position_seconds",
                "duration_seconds",
                "completed"
            ]
        );
        for (row, title) in rows[1..].iter().zip(titles) {
            assert_eq!(row.len(), 7);
            assert_eq!(row[2], title);
            assert_eq!(row[3], "/films/A, \"B\".mkv");
            assert_eq!(row[4], "600.0");
            assert_eq!(row[5], "7200.0");
            assert_eq!(row[6], "false");
        }
    }

    #[test]
    fn a_value_a_spreadsheet_would_run_is_written_as_text() {
        // A leading `=`, `+`, `-` or `@`, also after spaces, and a leading
        // tab or line break: what a spreadsheet runs as a formula.
        let dangerous = [
            "=1+1", "+A1", "-A1", "@SUM(A1)", " =1+1", "  \t=1+1", "\t=1+1", "\r=1+1", "\n=1+1",
        ];
        for value in dangerous {
            let rows = read_csv(&history_csv(&[entry("/films/a.mkv", Some(value))]));
            assert_eq!(
                rows[1][2],
                format!("'{value}"),
                "{value:?} was not written as text"
            );
            let rows = read_csv(&history_csv(&[entry(value, None)]));
            assert_eq!(
                rows[1][3],
                format!("'{value}"),
                "{value:?} in the location was not written as text"
            );
        }
        for harmless in ["Heat", "  Heat", "Älder", "Title = 1", "'=1+1"] {
            let rows = read_csv(&history_csv(&[entry("/films/a.mkv", Some(harmless))]));
            assert_eq!(rows[1][2], harmless);
        }
    }

    #[test]
    fn history_json_reads_back_with_serde_json() {
        let entries = vec![
            entry("/films/Heat.mkv", Some("Heat")),
            kinora_db::HistoryEntry {
                id: 7,
                location: "/shows/1923/S01E01\u{e4}\r\n.mkv".into(),
                title: None,
                file_id: Some(4),
                item_id: Some(9),
                started_at: 0,
                ended_at: None,
                position_ms: None,
                duration_ms: None,
                completed: true,
            },
        ];
        let json = history_json(&entries).unwrap();
        let back: Vec<kinora_db::HistoryEntry> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, entries);
        // The interface reads the camelCase names, as the CSV columns name them.
        assert!(json.contains("\"startedAt\""));
        assert!(json.contains("\"durationMs\""));
    }
}
