//! Tauri commands, grouped by subsystem. Each command is a thin adapter: it
//! validates input, calls into a `kinora-*` crate and maps errors.

mod app;
mod library;
mod playback;
mod settings;

pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        app::app_info,
        app::backup_database,
        settings::get_settings,
        settings::save_settings,
        library::list_libraries,
        library::create_library,
        library::rename_library,
        library::delete_library,
        library::add_library_folder,
        library::remove_library_folder,
        playback::player_open,
        playback::player_state,
        playback::player_command,
        playback::player_screenshot,
        playback::playback_history,
        playback::continue_watching,
        playback::playable_extensions,
    ]
}
