//! Tauri commands, grouped by subsystem. Each command is a thin adapter: it
//! validates input, calls into a `kinora-*` crate and maps errors.

mod app;
mod browse;
mod library;
mod metadata;
mod playback;
mod queue;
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
        browse::list_items,
        browse::item_detail,
        browse::home_rows,
        browse::set_watched,
        browse::set_favorite,
        browse::edit_item,
        browse::genres,
        browse::scan_library,
        browse::cancel_scan,
        browse::running_scans,
        metadata::match_library,
        metadata::cancel_matching,
        metadata::running_matches,
        metadata::search_metadata,
        metadata::apply_match,
        metadata::refresh_item_metadata,
        queue::play_item,
        queue::play_items,
        queue::queue_state,
        queue::queue_add,
        queue::queue_command,
        playback::player_open,
        playback::player_state,
        playback::player_command,
        playback::player_screenshot,
        playback::playback_history,
        playback::continue_watching,
        playback::playable_extensions,
    ]
}
