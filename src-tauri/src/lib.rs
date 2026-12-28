//! Kinora desktop application: wires the subsystems together and exposes
//! them to the React frontend as Tauri commands.

#[cfg(target_os = "android")]
mod android;
mod commands;
mod device;
mod dlna;
mod downloads;
mod error;
mod library;
#[cfg(target_os = "linux")]
mod linux_updates;
mod metadata;
mod network;
mod playback;
mod plugins;
mod profiles;
mod remote;
mod state;
mod video_area;

use kinora_core::{AppPaths, logging};
use tauri::Manager;

pub use error::{CommandError, CommandResult};
pub use state::AppState;

/// Start the application. Blocks until the last window closes.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = match AppPaths::discover().and_then(|p| p.ensure().map(|()| p)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Kinora cannot create its data directory: {e}");
            std::process::exit(1);
        }
    };
    let (profiles, paths) = match profiles::Profiles::open(&paths) {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("Cannot open Kinora profile: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = paths.ensure() {
        eprintln!("Cannot open Kinora data: {e}");
        std::process::exit(1)
    }
    // Keep the guard alive for the whole run so buffered log lines are flushed.
    let _log_guard = logging::init(&paths.logs())
        .map_err(|e| eprintln!("logging disabled: {e}"))
        .ok();
    tracing::info!(version = kinora_core::APP_VERSION, data = %paths.root().display(), "starting Kinora");

    // GTK uses the program name for xdg_toplevel.app_id. Match the desktop
    // file so compositors group Kinora's windows and find its icon.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && let Ok(id) = std::env::var("FLATPAK_ID")
    {
        gtk::glib::set_prgname(Some(id));
    }

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol("kinora-plugin", |ctx, request| {
            ctx.app_handle()
                .state::<std::sync::Arc<plugins::PluginService>>()
                .serve_script(request.uri().path())
        })
        .setup(move |app| {
            let state = tauri::async_runtime::block_on(AppState::initialise(paths.clone()))?;
            // Artwork and thumbnails are served from the data directory only.
            app.asset_protocol_scope()
                .allow_directory(paths.root(), true)?;
            let metadata = metadata::MetadataService::new(&state)?;
            // Automatic matching asks plugins after the built-in providers.
            let plugins = std::sync::Arc::new(plugins::PluginService::default());
            metadata.set_extras(plugins.clone());
            let network = tauri::async_runtime::block_on(network::NetworkService::start())?;
            let profile_id = profiles.active.clone();
            if profile_id.is_empty() {
                app.asset_protocol_scope()
                    .forbid_directory(paths.root().join("profiles"), true)?;
            }
            app.manage(profiles);
            app.manage(state);
            app.manage(metadata);
            app.manage(network);
            app.manage(dlna::MediaServers::default());
            let remote = remote::RemoteService::default();
            let downloads = downloads::DownloadService::for_profile(&paths);
            if let Err(e) = tauri::async_runtime::block_on(downloads.restart(
                &app.state::<AppState>().db,
                &paths,
                &remote,
            )) {
                tracing::warn!(error = %e, "could not resume interrupted downloads");
            }
            app.manage(remote);
            app.manage(downloads);
            app.manage(kinora_torrent::TorrentService::new(
                paths.root().join("cache").join("torrents"),
            ));
            app.manage(commands::stremio::Stremio::default());
            app.manage(playback::PlaybackService::new());
            app.manage(video_area::VideoArea::default());
            app.manage(library::LibraryService::default());
            app.manage(plugins);
            // Not by Tauri itself (`create` is false in the configuration): it
            // would do so before all this, and a page on a slow phone then asks
            // for what is not there yet.
            for window in app.config().app.windows.clone() {
                let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &window)?;
                let window = window
                    .initialization_script(format!("window.__KINORA_PROFILE__ = '{profile_id}';"));
                // The page needs to know from the start: it is used with a
                // remote control. Set by `Bridge.kt`.
                #[cfg(target_os = "android")]
                let window = window.initialization_script(format!(
                    "window.__KINORA_TV__ = {};",
                    std::env::var("KINORA_TV").is_ok_and(|v| v == "1")
                ));
                #[cfg(target_os = "linux")]
                let window = window.initialization_script(format!(
                    "window.__KINORA_DEB__ = {};",
                    linux_updates::supported()
                ));
                let _window = window.build()?;
                #[cfg(target_os = "linux")]
                if _window.label() == "main" {
                    app.state::<video_area::VideoArea>()
                        .install_wayland(&_window)?;
                }
            }
            start_plugins(app.handle().clone());
            start_library(app.handle().clone());
            library::LibraryService::start_network_rescans(app.handle().clone());
            #[cfg(target_os = "android")]
            android::ready(app.handle().clone());
            #[cfg(not(target_os = "android"))]
            open_from_command_line(app.handle().clone());
            Ok(())
        })
        .invoke_handler(commands::handler())
        .build(tauri::generate_context!());

    match result {
        Ok(app) => app.run(|handle, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(state) = handle.try_state::<AppState>()
            {
                tauri::async_runtime::block_on(state.shutdown());
            }
        }),
        Err(e) => {
            tracing::error!(error = %e, "Kinora failed to start");
            std::process::exit(1);
        }
    }
}

#[cfg(not(target_os = "android"))]
/// Play a file or URL given on the command line ("Open with Kinora").
fn open_from_command_line(app: tauri::AppHandle) {
    let Some(location) = std::env::args().skip(1).find(|a| !a.starts_with('-')) else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let service = app.state::<playback::PlaybackService>();
        match service.open(&app, location.clone(), true).await {
            Ok(r) => tracing::info!(location = %r.location, "opened from the command line"),
            Err(e) => {
                tracing::error!(%location, error = %e, "could not open file from the command line")
            }
        }
    });
}

/// Start folder watching and, if enabled, scan every library.
/// Load the enabled plugins in the background.
fn start_plugins(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        app.state::<std::sync::Arc<plugins::PluginService>>()
            .load_installed(&state)
            .await;
    });
}

fn start_library(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let service = app.state::<library::LibraryService>();
        if let Err(e) = service.refresh_watcher(&app).await {
            tracing::warn!(error = %e, "folder watching unavailable");
        }
        let state = app.state::<AppState>();
        if state.settings.read().await.library.scan_on_startup {
            match state.db.list_libraries().await {
                Ok(libs) => libs.iter().for_each(|l| {
                    service.start_scan(&app, l.id);
                }),
                Err(e) => tracing::warn!(error = %e, "could not list libraries"),
            }
        }
    });
}
