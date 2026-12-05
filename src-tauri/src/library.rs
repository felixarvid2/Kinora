//! Library scans and folder watching, run in the background.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kinora_library::{LibraryWatcher, ScanEvent, ScanOptions, scan_library};
use tauri::{AppHandle, Emitter, Manager};

use crate::metadata::MetadataService;
use crate::{AppState, CommandError, CommandResult};

pub const SCAN_EVENT: &str = "library://scan";
pub const CHANGED_EVENT: &str = "library://changed";

#[derive(Default)]
pub struct LibraryService {
    /// Running scans and their cancel flags.
    scans: Mutex<HashMap<i64, Arc<AtomicBool>>>,
    /// Libraries that changed while being scanned; scanned again afterwards.
    rescan: Mutex<Vec<i64>>,
    watcher: Mutex<Option<LibraryWatcher>>,
}

impl LibraryService {
    /// Start scanning a library in the background. Returns false if a scan
    /// of that library is already running (it is then repeated afterwards).
    pub fn start_scan(&self, app: &AppHandle, library_id: i64) -> bool {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut scans = self.scans.lock().unwrap_or_else(|e| e.into_inner());
            if scans.contains_key(&library_id) {
                self.rescan
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(library_id);
                return false;
            }
            scans.insert(library_id, Arc::clone(&cancel));
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            let generate_thumbnails = state.settings.read().await.library.generate_thumbnails;
            let options = ScanOptions {
                generate_thumbnails,
                cancel,
            };
            let emitter = app.clone();
            let progress = move |event: ScanEvent| {
                let _ = emitter.emit(SCAN_EVENT, &event);
            };
            let scanned =
                scan_library(&state.db, &state.paths, library_id, &options, &progress).await;
            if let Err(e) = &scanned {
                tracing::error!(library_id, error = %e, "scan failed");
                let _ = app.emit(SCAN_EVENT, serde_json::json!({ "type": "failed", "libraryId": library_id, "message": e.to_string() }));
            }
            let _ = app.emit(CHANGED_EVENT, library_id);
            // New items get their metadata looked up, unless the user keeps
            // Kinora offline.
            if scanned.is_ok() && state.settings.read().await.metadata.online_lookup {
                app.state::<MetadataService>()
                    .start(&app, library_id, false);
            }
            let service = app.state::<LibraryService>();
            service
                .scans
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&library_id);
            let again = {
                let mut pending = service.rescan.lock().unwrap_or_else(|e| e.into_inner());
                let again = pending.contains(&library_id);
                pending.retain(|id| *id != library_id);
                again
            };
            if again {
                service.start_scan(&app, library_id);
            }
        });
        true
    }

    pub fn cancel_scan(&self, library_id: i64) -> bool {
        match self
            .scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&library_id)
        {
            Some(flag) => {
                flag.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn running_scans(&self) -> Vec<i64> {
        self.scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect()
    }

    /// (Re)start folder watching to match the current libraries and settings.
    pub async fn refresh_watcher(&self, app: &AppHandle) -> CommandResult<()> {
        let state = app.state::<AppState>();
        let enabled = state.settings.read().await.library.watch_folders;
        let previous = self
            .watcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        drop(previous);
        if !enabled {
            return Ok(());
        }
        let folders: Vec<(i64, PathBuf)> = state
            .db
            .list_libraries()
            .await?
            .into_iter()
            .flat_map(|l| {
                l.folders
                    .into_iter()
                    .map(move |f| (l.id, PathBuf::from(f.path)))
            })
            .collect();
        if folders.is_empty() {
            return Ok(());
        }
        let (watcher, mut changes) = LibraryWatcher::start(&folders)
            .map_err(|e| CommandError::Internal(format!("folder watching failed: {e}")))?;
        *self.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(watcher);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(library_id) = changes.recv().await {
                tracing::debug!(library_id, "library folder changed");
                app.state::<LibraryService>().start_scan(&app, library_id);
            }
        });
        Ok(())
    }
}
