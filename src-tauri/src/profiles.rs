//! Keep the original root and key names for the existing viewer. Other
//! profiles have their own DB, backups, downloads, plugin state and key names.
//! A switch takes effect on restart so workers never change owners mid-job.
pub(crate) mod pin;
use crate::{CommandError, CommandResult};
use kinora_core::AppPaths;
use serde::Serialize;
use std::sync::{Mutex, atomic::AtomicBool};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    has_pin: bool,
    id: String,
    name: String,
}

pub struct Profiles {
    locked: AtomicBool,
    access: Mutex<()>,
    root: PathBuf,
    pub active: String,
}

fn valid(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
fn io(e: std::io::Error) -> CommandError {
    CommandError::Internal(e.to_string())
}
impl Profiles {
    pub fn open(base: &AppPaths) -> std::io::Result<(Self, AppPaths)> {
        let root = base.root().join("profiles");
        let active = match fs::read_to_string(root.join("active")) {
            Ok(id) => id,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let paths = if active.is_empty() {
            base.clone()
        } else if valid(&active) && root.join(&active).join("name").is_file() {
            AppPaths::at(root.join(&active))
        } else {
            return Err(std::io::Error::other("invalid local profile"));
        };
        let locked = AtomicBool::new(pin::path(&root, &active).try_exists()?);
        Ok((
            Self {
                root,
                active,
                locked,
                access: Mutex::new(()),
            },
            paths,
        ))
    }
    fn list(&self) -> CommandResult<Vec<Profile>> {
        let mut list = vec![Profile {
            has_pin: pin::path(&self.root, "").try_exists().map_err(io)?,
            id: String::new(),
            name: String::new(),
        }];
        if self.root.is_dir() {
            for entry in fs::read_dir(&self.root).map_err(io)? {
                let entry = entry.map_err(io)?;
                let id = entry.file_name().to_string_lossy().to_string();
                if valid(&id)
                    && entry.file_type().map_err(io)?.is_dir()
                    && let Ok(name) = fs::read_to_string(entry.path().join("name"))
                {
                    list.push(Profile {
                        has_pin: pin::path(&self.root, &id).try_exists().map_err(io)?,
                        id,
                        name,
                    });
                }
            }
        }
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(list)
    }

    fn select(&self, id: Option<String>, name: String) -> CommandResult<()> {
        let _busy = self
            .access
            .try_lock()
            .map_err(|_| CommandError::Invalid("pin_wait".into()))?;
        if self.locked() && id.is_none() {
            return Err(CommandError::Invalid("pin_locked".into()));
        }
        let profiles = self.list()?;
        fs::create_dir_all(&self.root).map_err(io)?;
        let id = match id {
            Some(id) if profiles.iter().any(|p| p.id == id) => id,
            Some(_) => return Err(CommandError::Invalid("Unknown profile".into())),
            None => {
                let name = name.trim();
                if name.is_empty()
                    || name.chars().count() > 40
                    || name.chars().any(char::is_control)
                    || profiles
                        .iter()
                        .any(|p| p.name.to_lowercase() == name.to_lowercase())
                {
                    return Err(CommandError::Invalid("Choose a unique profile name".into()));
                }
                let id = kinora_network::new_reference()
                    .trim_start_matches("network-source-")
                    .to_owned();
                if !valid(&id) {
                    return Err(CommandError::Internal("invalid profile ID".into()));
                }
                fs::create_dir(self.root.join(&id)).map_err(io)?;
                fs::write(self.root.join(&id).join("name"), name).map_err(io)?;
                id
            }
        };
        let temp = self.root.join(kinora_network::new_reference());
        fs::write(&temp, id).map_err(io)?;
        fs::rename(temp, self.root.join("active")).map_err(io)
    }
}

pub fn credential(root: &Path, original: String) -> String {
    if root
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "profiles")
        && let Some(id) = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|id| valid(id))
    {
        return format!("{original}-{id}");
    }
    original
}

#[tauri::command]
pub fn local_profiles(profiles: tauri::State<'_, Profiles>) -> CommandResult<Vec<Profile>> {
    profiles.list()
}
#[tauri::command]
pub fn switch_profile(
    profiles: tauri::State<'_, Profiles>,
    id: Option<String>,
    name: String,
) -> CommandResult<()> {
    profiles.select(id, name)?;
    crate::commands::tv::phone::close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_directories_and_credentials_without_moving_original_files() {
        let dir = tempfile::tempdir().unwrap();
        let base = AppPaths::at(dir.path());
        let (p, paths) = Profiles::open(&base).unwrap();
        assert_eq!(paths, base);
        fs::write(paths.database(), "original").unwrap();
        p.select(None, "Guest".into()).unwrap();
        let (p, guest) = Profiles::open(&base).unwrap();
        assert!(!guest.database().exists());
        assert_ne!(
            credential(guest.root(), "rd".into()),
            credential(base.root(), "rd".into())
        );
        assert!(p.select(Some("../".into()), "".into()).is_err());
        assert!(p.select(None, "guest".into()).is_err());
        p.select(Some(String::new()), String::new()).unwrap();
        assert_eq!(
            fs::read_to_string(Profiles::open(&base).unwrap().1.database()).unwrap(),
            "original"
        );
    }
}
