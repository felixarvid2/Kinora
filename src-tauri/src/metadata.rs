//! Online metadata matching, run in the background after scans and on
//! request. Wraps [`kinora_metadata::Matcher`] with the user's settings and
//! reports progress to the frontend.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use kinora_metadata::http::Http;
use kinora_metadata::{ExtraProviders, Matcher, MetadataError, ProviderConfig};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::library::CHANGED_EVENT;
use crate::{AppState, CommandError, CommandResult};

pub const METADATA_EVENT: &str = "library://metadata";

/// Progress of a library's metadata run, as sent to the frontend.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MetadataEvent {
    #[serde(rename_all = "camelCase")]
    Progress {
        library_id: i64,
        done: usize,
        total: usize,
        current: String,
    },
    #[serde(rename_all = "camelCase")]
    Finished {
        library_id: i64,
        report: kinora_metadata::MatchReport,
    },
    #[serde(rename_all = "camelCase")]
    Failed { library_id: i64, message: String },
}

#[derive(Default)]
pub struct MetadataService {
    /// Shared so every lookup counts against the same per-service limits.
    http: tokio::sync::OnceCell<Http>,
    runs: Mutex<HashMap<i64, Arc<AtomicBool>>>,
    /// Libraries to run again once their current run ends (new items
    /// arrived from a scan meanwhile).
    again: Mutex<HashSet<i64>>,
    /// The plugins, asked when the built-in provider has no match.
    extras: OnceLock<Arc<dyn ExtraProviders>>,
}

impl MetadataService {
    pub fn set_extras(&self, extras: Arc<dyn ExtraProviders>) {
        let _ = self.extras.set(extras);
    }

    /// A matcher configured from the current settings, or an error when the
    /// user turned online lookups off.
    pub async fn matcher(&self, state: &AppState) -> CommandResult<Matcher> {
        self.build(state, true).await
    }

    /// A matcher for work that never goes online (artwork from a file,
    /// undoing an artwork choice), available with lookups turned off.
    pub async fn offline_matcher(&self, state: &AppState) -> CommandResult<Matcher> {
        self.build(state, false).await
    }

    async fn build(&self, state: &AppState, online: bool) -> CommandResult<Matcher> {
        let settings = state.settings.read().await;
        let m = &settings.metadata;
        if online && !m.online_lookup {
            return Err(CommandError::Invalid(
                "online metadata lookup is turned off (Settings → Metadata)".into(),
            ));
        }
        let config = ProviderConfig {
            tmdb_api_key: m.tmdb_api_key.clone(),
            language: m.language.clone(),
            enabled: m.enabled_providers.clone(),
        };
        drop(settings);
        // Initialising TLS and loading system trust roots can wait until
        // this profile actually requests a matcher.
        let http = self
            .http
            .get_or_try_init(|| async {
                Http::new(Some(state.db.clone())).map_err(to_command_error)
            })
            .await?;
        let matcher =
            Matcher::with_http(http.clone(), state.db.clone(), state.paths.clone(), config);
        Ok(match self.extras.get() {
            Some(extras) if online => matcher.with_extras(Arc::clone(extras)),
            _ => matcher,
        })
    }

    /// Match the library's pending items in the background. With `retry`,
    /// items that found no match before are tried again. Returns false if
    /// a run is already going (it is then repeated afterwards).
    pub fn start(&self, app: &AppHandle, library_id: i64, retry: bool) -> bool {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
            if runs.contains_key(&library_id) {
                self.again
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(library_id);
                return false;
            }
            runs.insert(library_id, Arc::clone(&cancel));
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            let service = app.state::<MetadataService>();
            let result = match service.matcher(&state).await {
                Ok(matcher) => {
                    let emitter = app.clone();
                    let progress = move |done: usize, total: usize, current: &str| {
                        let _ = emitter.emit(
                            METADATA_EVENT,
                            MetadataEvent::Progress {
                                library_id,
                                done,
                                total,
                                current: current.to_string(),
                            },
                        );
                    };
                    matcher
                        .match_library(library_id, retry, &cancel, &progress)
                        .await
                        .map_err(|e| e.to_string())
                }
                Err(e) => Err(e.to_string()),
            };
            let event = match result {
                Ok(report) => {
                    tracing::info!(
                        library_id,
                        matched = report.matched,
                        no_match = report.no_match,
                        stopped = ?report.stopped,
                        "metadata run finished"
                    );
                    MetadataEvent::Finished { library_id, report }
                }
                Err(message) => {
                    tracing::warn!(library_id, %message, "metadata run failed");
                    MetadataEvent::Failed {
                        library_id,
                        message,
                    }
                }
            };
            let _ = app.emit(METADATA_EVENT, &event);
            let _ = app.emit(CHANGED_EVENT, library_id);
            service
                .runs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&library_id);
            let again = service
                .again
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&library_id);
            if again {
                service.start(&app, library_id, false);
            }
        });
        true
    }

    pub fn cancel(&self, library_id: i64) -> bool {
        match self
            .runs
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

    pub fn running(&self) -> Vec<i64> {
        self.runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect()
    }
}

pub fn to_command_error(e: MetadataError) -> CommandError {
    match e {
        MetadataError::Db(e) => e.into(),
        MetadataError::Unsupported(m) => CommandError::Invalid(m),
        other => CommandError::Internal(other.to_string()),
    }
}
