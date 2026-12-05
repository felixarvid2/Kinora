//! Kinora desktop application: wires the subsystems together and exposes
//! them to the React frontend as Tauri commands.

mod commands;
mod error;
mod playback;
mod state;

use kinora_core::{AppPaths, logging};
use tauri::Manager;

pub use error::{CommandError, CommandResult};
pub use state::AppState;

/// Start the desktop application. Blocks until the last window closes.
pub fn run() {
    let paths = match AppPaths::discover().and_then(|p| p.ensure().map(|()| p)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Kinora cannot create its data directory: {e}");
            std::process::exit(1);
        }
    };
    // Keep the guard alive for the whole run so buffered log lines are flushed.
    let _log_guard = logging::init(&paths.logs()).map_err(|e| eprintln!("logging disabled: {e}")).ok();
    tracing::info!(version = kinora_core::APP_VERSION, data = %paths.root().display(), "starting Kinora");

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let state = tauri::async_runtime::block_on(AppState::initialise(paths.clone()))?;
            app.manage(state);
            app.manage(playback::PlaybackService::new());
            Ok(())
        })
        .invoke_handler(commands::handler())
        .build(tauri::generate_context!());

    match result {
        Ok(app) => app.run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = handle.try_state::<AppState>() {
                    tauri::async_runtime::block_on(state.shutdown());
                }
            }
        }),
        Err(e) => {
            tracing::error!(error = %e, "Kinora failed to start");
            std::process::exit(1);
        }
    }
}
