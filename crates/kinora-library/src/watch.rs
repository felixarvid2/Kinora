//! Filesystem watching for library folders.
//!
//! Native watchers (inotify, FSEvents, ReadDirectoryChangesW) do not see
//! changes made by other machines on network shares, so only local folders
//! are watched; network libraries rely on scheduled or manual scans.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use notify_debouncer_full::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};
use tokio::sync::mpsc;

/// Changes are collected for this long before a library is rescanned.
pub const DEBOUNCE: Duration = Duration::from_secs(5);

/// Watches library folders and reports which library changed.
pub struct LibraryWatcher {
    _debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
    watched: usize,
}

impl LibraryWatcher {
    /// Watch `folders` (library id, path). Library ids with changes are sent
    /// on the returned channel, at most once per debounce period each.
    pub fn start(
        folders: &[(i64, PathBuf)],
    ) -> notify_debouncer_full::notify::Result<(Self, mpsc::UnboundedReceiver<i64>)> {
        let (tx, rx) = mpsc::unbounded_channel();
        let roots: Vec<(i64, PathBuf)> = folders
            .iter()
            .filter(|(_, p)| is_local(p) && p.is_dir())
            .cloned()
            .collect();
        let lookup = roots.clone();
        let mut debouncer = new_debouncer(DEBOUNCE, None, move |result: DebounceEventResult| {
            let Ok(events) = result else { return };
            let mut changed: HashMap<i64, ()> = HashMap::new();
            for event in events {
                if event.kind.is_access() {
                    continue;
                }
                for path in &event.paths {
                    if let Some((id, _)) = lookup.iter().find(|(_, root)| path.starts_with(root)) {
                        changed.insert(*id, ());
                    }
                }
            }
            for id in changed.into_keys() {
                let _ = tx.send(id);
            }
        })?;
        let mut watched = 0;
        for (_, root) in &roots {
            match debouncer.watch(root, RecursiveMode::Recursive) {
                Ok(()) => watched += 1,
                Err(e) => {
                    tracing::warn!(folder = %root.display(), error = %e, "cannot watch folder")
                }
            }
        }
        tracing::info!(folders = watched, "watching library folders");
        Ok((
            Self {
                _debouncer: debouncer,
                watched,
            },
            rx,
        ))
    }

    pub fn watched_folders(&self) -> usize {
        self.watched
    }
}

/// Paths on network mounts by URL or UNC name are not watched.
fn is_local(path: &Path) -> bool {
    let s = path.to_string_lossy();
    !(s.contains("://") || s.starts_with("\\\\") || s.starts_with("//"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reports_changes_in_watched_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (watcher, mut rx) =
            LibraryWatcher::start(&[(7, dir.path().to_path_buf()), (8, "smb://nas/x".into())])
                .unwrap();
        assert_eq!(watcher.watched_folders(), 1);
        tokio::time::sleep(Duration::from_millis(200)).await;
        std::fs::write(dir.path().join("new.mkv"), b"x").unwrap();
        let id = tokio::time::timeout(DEBOUNCE * 3, rx.recv())
            .await
            .expect("change reported")
            .unwrap();
        assert_eq!(id, 7);
    }

    #[test]
    fn network_paths_are_not_local() {
        assert!(!is_local(Path::new("smb://nas/share")));
        assert!(!is_local(Path::new("\\\\nas\\share")));
        assert!(is_local(Path::new("/home/me/Videos")));
    }
}
