use kinora_core::LibraryKind;
use kinora_db::{Library, LibraryFolder};
use tauri::{AppHandle, Emitter, State};

use crate::library::{CHANGED_EVENT, LibraryService};

use crate::{AppState, CommandError, CommandResult};

#[tauri::command]
pub async fn list_libraries(state: State<'_, AppState>) -> CommandResult<Vec<Library>> {
    Ok(state.db.list_libraries().await?)
}

#[tauri::command]
pub async fn create_library(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    kind: LibraryKind,
) -> CommandResult<Library> {
    let library = state.db.create_library(&name, kind).await?;
    let _ = app.emit(CHANGED_EVENT, library.id);
    Ok(library)
}

#[tauri::command]
pub async fn rename_library(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    name: String,
) -> CommandResult<()> {
    state.db.rename_library(id, &name).await?;
    let _ = app.emit(CHANGED_EVENT, id);
    Ok(())
}

#[tauri::command]
pub async fn delete_library(
    app: AppHandle,
    state: State<'_, AppState>,
    library: State<'_, LibraryService>,
    id: i64,
) -> CommandResult<()> {
    library.cancel_scan(id);
    state.db.delete_library(id).await?;
    let _ = app.emit(CHANGED_EVENT, id);
    library.refresh_watcher(&app).await
}

#[tauri::command]
pub async fn add_library_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    library: State<'_, LibraryService>,
    library_id: i64,
    path: String,
) -> CommandResult<LibraryFolder> {
    let p = std::path::Path::new(path.trim());
    if !p.is_absolute() || !p.is_dir() {
        return Err(CommandError::Invalid(format!("{path} is not a folder")));
    }
    // Store the canonical path so the same folder is never added twice under different spellings.
    let canonical = dunce_like(
        p.canonicalize()
            .map_err(|e| CommandError::Invalid(format!("{path}: {e}")))?,
    );
    let folder = state.db.add_library_folder(library_id, &canonical).await?;
    let _ = app.emit(CHANGED_EVENT, library_id);
    library.start_scan(&app, library_id);
    library.refresh_watcher(&app).await?;
    Ok(folder)
}

/// `canonicalize` on Windows returns `\\?\C:\...`; strip the verbatim prefix
/// for plain drive paths so stored paths stay readable and match what users type.
fn dunce_like(p: std::path::PathBuf) -> String {
    let s = p.to_string_lossy().into_owned();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.to_string(),
        _ => s,
    }
}

#[tauri::command]
pub async fn remove_library_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    library: State<'_, LibraryService>,
    folder_id: i64,
) -> CommandResult<()> {
    let library_id = state.db.remove_library_folder(folder_id).await?;
    state.db.prune_empty_items(library_id).await?;
    let _ = app.emit(CHANGED_EVENT, library_id);
    library.refresh_watcher(&app).await
}
