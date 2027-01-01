//! A local screen lock for a shared device. Never store a PIN in the library,
//! profile sync, JS storage or command errors. Local OS users with filesystem
//! access can reset this lock, so it is not an encryption boundary.
use super::{Profiles, io};
use crate::{CommandError, CommandResult};
use argon2::Argon2;
use argon2::password_hash::{
    PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::Manager;

#[derive(Serialize, Deserialize)]
struct Record {
    phc: String,
    failures: u32,
    after: i64,
}

pub(super) fn path(root: &Path, id: &str) -> PathBuf {
    let name = if id.is_empty() { "main" } else { id };
    root.join(format!("{name}.pin"))
}

fn error(code: &str) -> CommandError {
    CommandError::Invalid(code.into())
}
fn valid(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

impl Record {
    fn new(pin: &str) -> CommandResult<Self> {
        if !valid(pin) {
            return Err(error("pin_format"));
        }
        let salt = SaltString::generate(&mut OsRng);
        let phc = Argon2::default()
            .hash_password(pin.as_bytes(), &salt)
            .map_err(|_| error("pin_unavailable"))?
            .to_string();
        Ok(Self {
            phc,
            failures: 0,
            after: 0,
        })
    }

    fn save(&self, path: &Path) -> CommandResult<()> {
        let dir = path.parent().ok_or_else(|| error("pin_unavailable"))?;
        fs::create_dir_all(dir).map_err(io)?;
        let tmp = dir.join(kinora_network::new_reference());
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(io)?;
        let result = (|| {
            let bytes = serde_json::to_vec(self).map_err(|_| error("pin_unavailable"))?;
            file.write_all(&bytes).map_err(io)?;
            file.sync_all().map_err(io)?;
            drop(file);
            fs::rename(&tmp, path).map_err(io)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    // Persist the delay with the hash so restarting the app does not give
    // extra attempts. Serialise verification and changes per running app.
    fn verify(path: &Path, pin: &str, now: i64) -> CommandResult<()> {
        let mut record: Self = serde_json::from_slice(&fs::read(path).map_err(io)?)
            .map_err(|_| error("pin_unavailable"))?;
        if record.after > now && record.after <= now.saturating_add(5 * 60) {
            return Err(error("pin_wait"));
        }
        let hash = PasswordHash::new(&record.phc).map_err(|_| error("pin_unavailable"))?;
        if !valid(pin)
            || Argon2::default()
                .verify_password(pin.as_bytes(), &hash)
                .is_err()
        {
            record.failures = record.failures.saturating_add(1);
            let delay = match record.failures {
                1..=4 => 0,
                5..=7 => 30,
                _ => 300,
            };
            record.after = now.saturating_add(delay);
            record.save(path)?;
            return Err(error(if delay > 0 { "pin_wait" } else { "pin_wrong" }));
        }
        if record.failures != 0 {
            record.failures = 0;
            record.after = 0;
            record.save(path)?;
        }
        Ok(())
    }
}

impl Profiles {
    pub(crate) fn locked(&self) -> bool {
        self.locked.load(Ordering::Acquire)
    }

    pub(crate) fn permits(&self, command: &str) -> bool {
        !self.locked()
            || matches!(
                command,
                "local_profiles" | "unlock_profile" | "switch_profile" | "restart_app"
            )
    }

    fn update(&self, old: &str, new: Option<&str>, now: i64) -> CommandResult<()> {
        let _busy = self.access.try_lock().map_err(|_| error("pin_wait"))?;
        if self.locked() {
            return Err(error("pin_locked"));
        }
        let file = path(&self.root, &self.active);
        if file.try_exists().map_err(io)? {
            Record::verify(&file, old, now)?;
        }
        match new {
            Some(pin) => Record::new(pin)?.save(&file),
            None => fs::remove_file(&file).map_err(io),
        }
    }

    fn unlock(
        &self,
        pin: &str,
        now: i64,
        activate: impl FnOnce() -> CommandResult<()>,
    ) -> CommandResult<()> {
        let _busy = self.access.try_lock().map_err(|_| error("pin_wait"))?;
        if !self.locked() {
            return Ok(());
        }
        Record::verify(&path(&self.root, &self.active), pin, now)?;
        activate()?;
        self.locked.store(false, Ordering::Release);
        Ok(())
    }
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[tauri::command]
pub async fn unlock_profile(app: tauri::AppHandle, pin: String) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Profiles>().unlock(&pin, now(), || {
            crate::activate_profile(&app).map_err(|_| error("pin_unavailable"))
        })
    })
    .await
    .map_err(|_| error("pin_unavailable"))?
}

#[tauri::command]
pub async fn change_profile_pin(
    app: tauri::AppHandle,
    current: String,
    new_pin: Option<String>,
) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Profiles>()
            .update(&current, new_pin.as_deref(), now())
    })
    .await
    .map_err(|_| error("pin_unavailable"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinora_core::AppPaths;
    #[test]
    fn lock_is_scoped_survives_restart_and_authorizes_before_starting_any_work() {
        let dir = tempfile::tempdir().unwrap();
        let base = AppPaths::at(dir.path());
        let open = || Profiles::open(&base).unwrap().0;
        let p = open();
        assert!(!p.locked());
        for v in ["", "12", "1a23", "123456789", "４５６７"] {
            assert!(p.update("", Some(v), 0).is_err());
        }
        p.update("", Some("0074"), 0).unwrap();
        assert!(p.list().unwrap()[0].has_pin);
        let text = fs::read_to_string(path(&p.root, "")).unwrap();
        assert!(text.contains("$argon2id$") && !text.contains("\"0074\""));
        let p = open();
        assert!(p.locked() && p.permits("unlock_profile"));
        for c in [
            "get_settings",
            "player_open",
            "screen_exchange",
            "screen_stage",
            "app_info",
            "change_profile_pin",
            "list_libraries",
            "stream_activity",
        ] {
            assert!(!p.permits(c));
        }
        assert!(p.update("0074", None, 0).is_err());
        assert!(p.select(None, "Guest".into()).is_err());
        for _ in 0..5 {
            assert!(p.unlock("0000", 50, || panic!()).is_err());
        }
        let p = open();
        assert_eq!(
            p.unlock("0074", 79, || panic!()).unwrap_err().to_string(),
            "pin_wait"
        );
        assert!(p.unlock("0074", 81, || Err(error("busy"))).is_err());
        assert!(p.locked());
        p.unlock("0074", 82, || Ok(())).unwrap();
        assert!(p.permits("get_settings"));
        assert!(p.update("", None, 83).is_err());
        p.update("0074", Some("102030"), 84).unwrap();
        p.select(None, "Guest".into()).unwrap();
        let guest = open();
        assert!(!guest.locked());
        guest.update("", Some("7777"), 84).unwrap();
        guest.select(Some(String::new()), String::new()).unwrap();
        let p = open();
        assert!(p.unlock("7777", 85, || panic!()).is_err());
        p.unlock("102030", 86, || Ok(())).unwrap();
        p.update("102030", None, 86).unwrap();
        assert!(!open().locked());
        assert!(
            open()
                .list()
                .unwrap()
                .iter()
                .any(|v| v.id == guest.active && v.has_pin)
        );
    }
}
