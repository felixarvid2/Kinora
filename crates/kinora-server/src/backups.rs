//! Server-only SQLite snapshots. The operator chooses the directory. The
//! browser can request a backup but cannot choose paths or read the files.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::fs;

pub(crate) struct Backups {
    directory: PathBuf,
    hours: Option<u64>,
    keep: usize,
    running: Arc<tokio::sync::Semaphore>,
    failed: AtomicBool,
}

/// One verified backup for an operator or a package upgrade.
pub async fn snapshot(db: &Database, folder: PathBuf, keep: usize) -> anyhow::Result<()> {
    Backups::new(folder, None, keep).write(db).await
}

fn millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn timestamp(name: &str) -> Option<u64> {
    let (time, suffix) = name
        .strip_prefix("kinora-server-")?
        .strip_suffix(".sqlite")?
        .split_once('-')?;
    if time.len() != 13
        || !time.bytes().all(|x| x.is_ascii_digit())
        || suffix.len() != 12
        || !suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    time.parse().ok()
}

impl Backups {
    pub(crate) fn new(directory: PathBuf, hours: Option<u64>, keep: usize) -> Self {
        Self {
            directory,
            hours: hours.map(|n| n.clamp(1, 8760)),
            keep: keep.clamp(1, 365),
            running: Arc::new(tokio::sync::Semaphore::new(1)),
            failed: AtomicBool::new(false),
        }
    }

    async fn files(&self) -> std::io::Result<Vec<(u64, PathBuf)>> {
        let mut dir = match fs::read_dir(&self.directory).await {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut found = Vec::new();
        while let Some(entry) = dir.next_entry().await? {
            if let Some(time) = timestamp(&entry.file_name().to_string_lossy())
                && entry.file_type().await?.is_file()
            {
                found.push((time, entry.path()));
            }
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        Ok(found)
    }

    pub(crate) async fn info(&self) -> serde_json::Value {
        let entries = self.files().await;
        let failed = entries.is_err() || self.failed.load(Ordering::Acquire);
        let entries = entries.unwrap_or_default();
        json!({"hours":self.hours, "keep":self.keep, "count":entries.len(),
            "last":entries.first().map(|f| f.0), "failed":failed,
            "running":self.running.available_permits()==0})
    }

    async fn write(&self, db: &Database) -> anyhow::Result<()> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(&self.directory).await?;
        let temp = tempfile::Builder::new()
            .prefix(".kinora-")
            .rand_bytes(12)
            .tempdir_in(&self.directory)?;
        let file = temp.path().join("snapshot.sqlite");
        db.backup_server_to(&file).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).await?;
        }
        // Windows FlushFileBuffers needs write access. Open the verified
        // snapshot in place, without creating or truncating it.
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .await?
            .sync_all()
            .await?;
        let suffix = temp
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix(".kinora-"))
            .ok_or_else(|| anyhow::anyhow!("invalid staging name"))?;
        let name = format!("kinora-server-{}-{suffix}.sqlite", millis());
        anyhow::ensure!(timestamp(&name).is_some(), "check the system clock");
        let target = self.directory.join(name);
        // A Windows reader can briefly hold the file without FILE_SHARE_DELETE
        // after verification. Retry only the atomic rename, never rotate the
        // previous copy on a failed publish.
        let mut retries = [25, 50, 100, 200, 400].into_iter();
        loop {
            match fs::rename(&file, &target).await {
                Ok(()) => break,
                Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                    let Some(ms) = retries.next() else {
                        return Err(e.into());
                    };
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
        #[cfg(unix)]
        fs::File::open(&self.directory).await?.sync_all().await?;
        // Never rotate a good copy before the replacement is visible and
        // checked. Retain the just-created file even if the clock moved back.
        for (_, path) in self
            .files()
            .await?
            .into_iter()
            .filter(|(_, p)| p != &target)
            .skip(self.keep - 1)
        {
            fs::remove_file(path).await?;
        }
        Ok(())
    }

    pub(crate) fn start(state: &Shared) -> ApiResult<()> {
        let permit = state
            .backups
            .running
            .clone()
            .try_acquire_owned()
            .map_err(|_| ApiError::Busy("a backup is in progress".into()))?;
        let state = state.clone();
        tokio::spawn(async move {
            let _guard = permit;
            let result = state.backups.write(&state.db).await;
            state
                .backups
                .failed
                .store(result.is_err(), Ordering::Release);
            if let Err(e) = result {
                tracing::warn!(error=%e,"server backup failed");
            }
        });
        Ok(())
    }

    pub(crate) fn schedule(state: &Shared) -> Option<AbortOnDrop> {
        let period = state.backups.hours? * 3_600_000;
        let state = state.clone();
        Some(AbortOnDrop(tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let files = state.backups.files().await.unwrap_or_default();
                if files
                    .first()
                    .is_none_or(|(t, _)| millis().saturating_sub(*t) >= period)
                {
                    let _ = Self::start(&state);
                }
            }
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_checked_private_snapshots_rotate_and_sessions_are_removed() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("original.db"))
            .await
            .unwrap();
        let u = db
            .create_user("test", "saved-password-hash", true)
            .await
            .unwrap();
        db.create_session(u.id, b"sample", None, 3600)
            .await
            .unwrap();
        let dir = root.path().join("copies");
        let b = Backups::new(dir.clone(), Some(4), 2);
        b.write(&db).await.unwrap();
        let unrelated = dir.join("kinora-server-other.sqlite");
        fs::write(&unrelated, b"keep").await.unwrap();
        b.write(&db).await.unwrap();
        b.write(&db).await.unwrap();
        let files = b.files().await.unwrap();
        assert_eq!(files.len(), 2);
        assert!(unrelated.exists());
        for (_, file) in files {
            Database::verify_backup(&file).await.unwrap();
            let copy = Database::open(&file).await.unwrap();
            assert!(copy.session_user(b"sample").await.unwrap().is_none());
            assert!(copy.has_admin_with_password().await.unwrap());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&file).await.unwrap().permissions().mode() & 0o077,
                    0
                );
            }
        }
        assert!(db.session_user(b"sample").await.unwrap().is_some());
    }
}
