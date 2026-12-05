use kinora_core::LibraryKind;
use kinora_db::{Library, LibraryFolder};
use tauri::State;

use crate::{AppState, CommandError, CommandResult};

#[tauri::command]
pub async fn list_libraries(state: State<'_, AppState>) -> CommandResult<Vec<Library>> {
    Ok(state.db.list_libraries().await?)
}

#[tauri::command]
pub async fn create_library(
    state: State<'_, AppState>,
    name: String,
    kind: LibraryKind,
) -> CommandResult<Library> {
    Ok(state.db.create_library(&name, kind).await?)
}

#[tauri::command]
pub async fn rename_library(
    state: State<'_, AppState>,
    id: i64,
    name: String,
) -> CommandResult<()> {
    Ok(state.db.rename_library(id, &name).await?)
}

#[tauri::command]
pub async fn delete_library(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.db.delete_library(id).await?)
}

#[tauri::command]
pub async fn add_library_folder(
    state: State<'_, AppState>,
    library_id: i64,
    path: String,
) -> CommandResult<LibraryFolder> {
    let p = std::path::Path::new(&path);
    if !p.is_absolute() || !p.is_dir() {
        return Err(CommandError::Invalid(format!("{path} is not a folder")));
    }
    Ok(state.db.add_library_folder(library_id, &path).await?)
}

#[tauri::command]
pub async fn remove_library_folder(
    state: State<'_, AppState>,
    folder_id: i64,
) -> CommandResult<()> {
    Ok(state.db.remove_library_folder(folder_id).await?)
}
