//! What the interface needs on a phone and a desktop has by itself: a file
//! picker for shared storage with the permission it takes, and a full screen
//! that follows the film. The Android calls are in `android.rs`; everything
//! that is not Android is here, so that it is tested on any system.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{CommandError, CommandResult};

/// A storage volume: the phone's own, or a memory card.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Root {
    pub path: PathBuf,
    pub name: String,
}

/// A folder in the file picker.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceFolder {
    /// `None` for the list of volumes.
    path: Option<String>,
    name: String,
    /// Where "up" leads; `None` with `path` set is the list of volumes.
    parent: Option<String>,
    /// Nothing is above it.
    top: bool,
    entries: Vec<DeviceEntry>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEntry {
    name: String,
    path: String,
    is_dir: bool,
    size: Option<u64>,
}

/// The folder `path` inside one of `roots`, folders first, hidden files left
/// out; the volumes themselves without a `path`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn list_folder(roots: &[Root], path: Option<&Path>) -> CommandResult<DeviceFolder> {
    let text = |p: &Path| p.display().to_string();
    let path = match (path, roots) {
        // One volume: nothing to choose between.
        (None, [only]) => only.path.as_path(),
        (None, _) => {
            return Ok(DeviceFolder {
                path: None,
                name: String::new(),
                parent: None,
                top: true,
                entries: roots
                    .iter()
                    .map(|r| DeviceEntry {
                        name: r.name.clone(),
                        path: text(&r.path),
                        is_dir: true,
                        size: None,
                    })
                    .collect(),
            });
        }
        (Some(p), _) => p,
    };
    // Shared storage only, also when the path climbs with `..` or a link.
    let real = path
        .canonicalize()
        .map_err(|e| CommandError::NotFound(format!("cannot open {}: {e}", path.display())))?;
    let inside = |r: &&Root| {
        path.starts_with(&r.path) && real.starts_with(r.path.canonicalize().unwrap_or_default())
    };
    let root = roots.iter().find(inside).ok_or_else(|| {
        CommandError::Invalid(format!("{} is not in shared storage", path.display()))
    })?;
    let mut entries: Vec<DeviceEntry> = std::fs::read_dir(path)
        .map_err(|e| CommandError::Invalid(format!("cannot open {}: {e}", path.display())))?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let meta = std::fs::metadata(e.path()).ok()?;
            (!name.starts_with('.')).then(|| DeviceEntry {
                path: text(&e.path()),
                is_dir: meta.is_dir(),
                size: meta.is_file().then_some(meta.len()),
                name,
            })
        })
        .collect();
    entries.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
    let at_root = path == root.path;
    Ok(DeviceFolder {
        path: Some(text(path)),
        name: if at_root {
            root.name.clone()
        } else {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        },
        parent: path.parent().filter(|_| !at_root).map(text),
        top: at_root && roots.len() == 1,
        entries,
    })
}

#[cfg(not(target_os = "android"))]
fn only_android<T>() -> CommandResult<T> {
    Err(CommandError::Invalid("only on Android".into()))
}

/// Native code selects and verifies the package. The page never gives the
/// installer a URL or file path.
#[tauri::command]
pub async fn app_update(
    state: tauri::State<'_, crate::AppState>,
    action: String,
    version: Option<String>,
) -> CommandResult<serde_json::Value> {
    #[cfg(target_os = "linux")]
    return crate::linux_updates::run(&state.paths, &action, version.as_deref()).await;
    #[cfg(not(target_os = "linux"))]
    let _ = state;
    #[cfg(target_os = "android")]
    return tokio::task::spawn_blocking(move || crate::android::app_update(action, version))
        .await
        .map_err(|e| CommandError::Internal(e.to_string()))?;
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    {
        let _ = (action, version);
        Err(CommandError::Invalid("updates unavailable".into()))
    }
}

/// Whether Kinora may read the files on the phone.
#[tauri::command]
pub async fn storage_access() -> CommandResult<bool> {
    #[cfg(target_os = "android")]
    return crate::android::storage_allowed();
    #[cfg(not(target_os = "android"))]
    only_android()
}

/// Open Android's settings page (or question) for it.
#[tauri::command]
pub async fn ask_for_storage_access() -> CommandResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::ask_for_storage();
    #[cfg(not(target_os = "android"))]
    only_android()
}

/// A folder in shared storage, for the file picker.
#[tauri::command]
pub async fn browse_device(path: Option<PathBuf>) -> CommandResult<DeviceFolder> {
    #[cfg(target_os = "android")]
    {
        let roots = crate::android::storage_roots()?;
        tokio::task::spawn_blocking(move || list_folder(&roots, path.as_deref()))
            .await
            .map_err(|e| CommandError::Internal(e.to_string()))?
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        only_android()
    }
}

/// Full screen (`on`) and active playback (`keep_awake`) are independent.
/// Dispatch in order with set_video_area when switching between the two views.
#[tauri::command]
pub fn watching(on: bool, width: i32, height: i32, keep_awake: bool) -> CommandResult<()> {
    #[cfg(target_os = "android")]
    return crate::android::watching(on, width, height, keep_awake);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (on, width, height, keep_awake);
        only_android()
    }
}

pub fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return crate::android::open_url(url).map_err(|e| e.to_string());
    #[cfg(not(target_os = "android"))]
    open::that_detached(url).map_err(|e| e.to_string())
}

/// What the notification and the lock screen show about the player.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct Playing {
    pub active: bool,
    pub paused: bool,
    pub casting: bool,
    pub buffering: bool,
    pub title: String,
    pub subtitle: String,
    /// Milliseconds; -1 is an unknown length.
    pub position: i64,
    pub duration: i64,
    pub speed: f64,
    pub has_next: bool,
    pub has_previous: bool,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl Playing {
    /// Whether `self`, `elapsed_ms` after `before` was shown, says anything
    /// new. The system counts the position on by itself while playing.
    pub fn differs_from(&self, before: &Playing, elapsed_ms: i64) -> bool {
        // Refresh the service's short relay lease while the TV is active.
        if self.casting && (!self.paused || self.buffering) && elapsed_ms >= 30_000 {
            return true;
        }
        let expected = if before.paused || before.buffering || !before.active {
            before.position
        } else {
            before.position + (elapsed_ms as f64 * before.speed) as i64
        };
        let rest = |p: &Playing| Playing {
            position: 0,
            ..p.clone()
        };
        rest(self) != rest(before) || (self.position - expected).abs() > 1500
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(f: &DeviceFolder) -> Vec<&str> {
        f.entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn the_picker_lists_shared_storage_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let phone = dir.path().join("phone");
        let card = dir.path().join("card");
        std::fs::create_dir_all(phone.join("Movies/Åäö")).unwrap();
        std::fs::create_dir_all(phone.join(".thumbnails")).unwrap();
        std::fs::create_dir_all(&card).unwrap();
        std::fs::create_dir_all(dir.path().join("phone-private")).unwrap();
        std::fs::write(phone.join("Movies/b.mkv"), b"12345").unwrap();
        std::fs::write(phone.join("Movies/A.mkv"), b"1").unwrap();
        let roots = [
            Root {
                path: phone.clone(),
                name: "Phone".into(),
            },
            Root {
                path: card.clone(),
                name: "Card".into(),
            },
        ];

        let top = list_folder(&roots, None).unwrap();
        assert_eq!(
            (top.path.as_deref(), names(&top)),
            (None, vec!["Phone", "Card"])
        );

        let root = list_folder(&roots, Some(&phone)).unwrap();
        assert_eq!(
            (root.name.as_str(), root.parent.as_deref()),
            ("Phone", None)
        );
        assert_eq!(names(&root), ["Movies"]);
        assert!(top.top && !root.top);

        let movies = list_folder(&roots, Some(&phone.join("Movies"))).unwrap();
        assert_eq!(names(&movies), ["Åäö", "A.mkv", "b.mkv"]);
        assert_eq!(movies.entries[2].size, Some(5));
        assert_eq!(movies.parent.as_deref(), phone.to_str());

        // One volume opens at once.
        let only = list_folder(&roots[..1], None).unwrap();
        assert!(only.top);
        assert_eq!(names(&only), ["Movies"]);

        for outside in [
            dir.path().to_path_buf(),
            dir.path().join("phone-private"),
            phone.join("Movies/../../phone-private"),
            "/etc".into(),
        ] {
            assert!(
                matches!(
                    list_folder(&roots, Some(&outside)),
                    Err(CommandError::Invalid(_))
                ),
                "{}",
                outside.display()
            );
        }
        assert!(matches!(
            list_folder(&roots, Some(&phone.join("gone"))),
            Err(CommandError::NotFound(_))
        ));
    }

    #[test]
    #[cfg(unix)]
    fn a_link_does_not_lead_out_of_shared_storage() {
        let dir = tempfile::tempdir().unwrap();
        let phone = dir.path().join("phone");
        std::fs::create_dir_all(&phone).unwrap();
        std::fs::create_dir_all(dir.path().join("private")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("private"), phone.join("link")).unwrap();
        let roots = [Root {
            path: phone.clone(),
            name: "Phone".into(),
        }];
        assert!(list_folder(&roots, Some(&phone.join("link"))).is_err());
    }

    #[test]
    fn the_notification_changes_only_for_news() {
        let playing = Playing {
            active: true,
            title: "Heat".into(),
            position: 10_000,
            duration: 100_000,
            speed: 1.0,
            ..Default::default()
        };
        let at = |position| Playing {
            position,
            ..playing.clone()
        };
        assert!(!at(12_000).differs_from(&playing, 2_000));
        assert!(at(40_000).differs_from(&playing, 2_000), "a seek");
        let paused = Playing {
            paused: true,
            ..at(12_000)
        };
        assert!(paused.differs_from(&playing, 2_000));
        assert!(!paused.differs_from(&paused, 60_000));
        let fast = Playing {
            speed: 2.0,
            ..playing.clone()
        };
        let later = Playing {
            position: 14_000,
            ..fast.clone()
        };
        assert!(!later.differs_from(&fast, 2_000));
    }

    #[test]
    fn refresh_only_an_active_cast_and_hold_the_buffering_clock() {
        let cast = Playing {
            active: true,
            casting: true,
            speed: 1.,
            ..Playing::default()
        };
        let later = Playing {
            position: 30_000,
            ..cast.clone()
        };
        assert!(later.differs_from(&cast, 30_000));
        let waiting = Playing {
            buffering: true,
            ..cast.clone()
        };
        assert!(waiting.differs_from(&cast, 0));
        assert!(!waiting.differs_from(&waiting, 20_000));
        assert!(waiting.differs_from(&waiting, 30_000));
        let paused = Playing {
            paused: true,
            ..cast
        };
        assert!(!paused.differs_from(&paused, 60_000));
    }
}
