use kinora_core::AppSettings;
use tauri::State;

use crate::playback::PlaybackService;
use crate::{AppState, CommandResult};

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<AppSettings> {
    Ok(state.settings.read().await.clone())
}

/// Validate, persist and apply new settings. Returns what was stored.
#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    settings: AppSettings,
) -> CommandResult<AppSettings> {
    state.db.save_settings(&settings).await?;
    *state.settings.write().await = settings.clone();
    playback.settings_changed();
    Ok(settings)
}
