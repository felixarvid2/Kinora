use kinora_core::AppSettings;
use tauri::{AppHandle, State};

use crate::library::LibraryService;

use crate::playback::PlaybackService;
use crate::{AppState, CommandResult};

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<AppSettings> {
    Ok(state.settings.read().await.clone())
}

/// Validate, persist and apply new settings. Returns what was stored.
#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    library: State<'_, LibraryService>,
    playback: State<'_, PlaybackService>,
    settings: AppSettings,
) -> CommandResult<AppSettings> {
    settings.validate()?;
    let address = &settings.subtitles.translation_endpoint;
    if !address.is_empty() {
        kinora_network::translation::endpoint(address)
            .map_err(|e| crate::CommandError::Invalid(e.to_string()))?;
    }
    let mut current = state.settings.write().await;
    if let Err(error) = playback.apply_presentation(&current, &settings) {
        let _ = playback.apply_presentation(&settings, &current);
        return Err(error);
    }
    if let Err(error) = state.db.save_settings(&settings).await {
        let _ = playback.apply_presentation(&settings, &current);
        return Err(error.into());
    }
    *current = settings.clone();
    drop(current);
    #[cfg(target_os = "android")]
    crate::android::output::refresh();
    playback.settings_changed();
    library.refresh_watcher(&app).await?;
    Ok(settings)
}
