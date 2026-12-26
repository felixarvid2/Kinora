//! Download Kinora's amd64 Debian release. Only an explicit Install action
//! hands it to the desktop package installer, which handles authorisation.
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kinora_core::{APP_VERSION, AppPaths};
use reqwest::{Client, redirect};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::{CommandError, CommandResult};

const FEED: &str = "https://api.github.com/repos/felixarvid2/Kinora/releases?per_page=20";
const RELEASES: &str = "https://github.com/felixarvid2/Kinora/releases/download";
const INTERVAL: u64 = 6 * 60 * 60;
const MAX_SIZE: u64 = 256 * 1024 * 1024;
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn supported() -> bool {
    cfg!(target_arch = "x86_64")
        && Path::new("/usr/bin/dpkg-deb").is_file()
        && Path::new("/usr/bin/apt").is_file()
        && std::env::var_os("APPIMAGE").is_none()
        && !Path::new("/.flatpak-info").exists()
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Package {
    version: Version,
    size: u64,
    sha256: String,
}

impl Package {
    fn url(&self) -> String {
        let v = &self.version;
        format!("{RELEASES}/v{v}/Kinora_{v}_amd64.deb")
    }

    async fn verify(&self, path: &Path) -> Result<()> {
        let meta = tokio::fs::symlink_metadata(path).await?;
        if !meta.is_file() || meta.len() != self.size || self.size > MAX_SIZE {
            return Err("wrong package size".into());
        }
        let mut file = tokio::fs::File::open(path).await?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 65536];
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        if format!("{:x}", hash.finalize()) != self.sha256 {
            return Err("package checksum mismatch".into());
        }
        let fields = Command::new("/usr/bin/dpkg-deb")
            .arg("--field")
            .arg(path)
            .args(["Package", "Version", "Architecture"])
            .env("LC_ALL", "C")
            .output()
            .await?;
        let expected = format!(
            "Package: kinora\nVersion: {}\nArchitecture: amd64\n",
            self.version
        );
        if !fields.status.success() || fields.stdout != expected.as_bytes() {
            return Err("wrong package, version or architecture".into());
        }
        Ok(())
    }

    async fn download(&self, client: &Client, path: &Path) -> Result<()> {
        let mut response = client.get(self.url()).send().await?.error_for_status()?;
        let tmp = NamedTempFile::new_in(path.parent().ok_or("missing cache directory")?)?;
        let mut file = tokio::fs::File::from_std(tmp.reopen()?);
        let mut remaining = self.size;
        while let Some(chunk) = response.chunk().await? {
            remaining = remaining
                .checked_sub(chunk.len() as u64)
                .ok_or("oversized package")?;
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);
        self.verify(tmp.path()).await?;
        tmp.persist(path)?;
        Ok(())
    }
}

// The latest release may lack this architecture. Only stable public
// packages qualify. Never accept a URL or local path from the feed.
fn select(releases: Vec<Release>, current: &Version) -> Result<Option<Package>> {
    let candidate = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let v = Version::parse(r.tag_name.strip_prefix('v')?).ok()?;
            if &v <= current || !v.pre.is_empty() || !v.build.is_empty() {
                return None;
            }
            let name = format!("Kinora_{v}_amd64.deb");
            let asset = r
                .assets
                .into_iter()
                .find(|a| a.name == name && a.state == "uploaded")?;
            Some((v, asset))
        })
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((version, asset)) = candidate else {
        return Ok(None);
    };
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("missing GitHub package checksum")?;
    if !(1..=MAX_SIZE).contains(&asset.size) {
        return Err("invalid package size".into());
    }
    Ok(Some(Package {
        version,
        size: asset.size,
        sha256: digest.to_ascii_lowercase(),
    }))
}

fn github() -> Result<Client> {
    Ok(Client::builder()
        .user_agent("Kinora-Linux")
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 5
                && matches!(
                    attempt.url().host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.error("unexpected release redirect")
            }
        }))
        .build()?)
}

async fn latest(client: &Client, current: &Version) -> Result<Option<Package>> {
    let mut response = client
        .get(FEED)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return Err("release feed too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    select(serde_json::from_slice(&bytes)?, current)
}

#[derive(Serialize, Deserialize)]
struct Cache {
    installed: Version,
    checked: u64,
    package: Option<Package>,
}

fn open_installer(path: &Path) -> io::Result<()> {
    // Desktop handlers include Ubuntu App Center and KDE Discover. Prefer
    // GDebi if available, as some desktops associate .deb with an archiver.
    if Path::new("/usr/bin/gdebi-gtk").is_file()
        && open::with_detached(path, "/usr/bin/gdebi-gtk").is_ok()
    {
        return Ok(());
    }
    open::that_detached(path)
}

async fn check(
    dir: &Path,
    current: Version,
    action: &str,
    requested: Option<&str>,
) -> Result<Value> {
    let _guard = LOCK.lock().await;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let dir = dir.canonicalize()?;
    let path = dir.join("Kinora_amd64.deb");
    let metadata = dir.join("release.json");
    let cache = std::fs::read(&metadata)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Cache>(&bytes).ok())
        .filter(|c| c.installed == current);
    let cached = cache
        .as_ref()
        .and_then(|c| c.package.as_ref())
        .filter(|p| p.version > current);
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let ready = |p: &Package| json!({"status":"ready","version":p.version,"path":path});
    let up_to_date = json!({"status":"current"});

    if action == "install" {
        let pkg = cached
            .filter(|p| requested == Some(p.version.to_string().as_str()))
            .ok_or("check for updates again")?;
        pkg.verify(&path).await?;
        return tokio::task::spawn_blocking(move || {
            if open_installer(&path).is_ok() {
                json!({"status":"opened"})
            } else {
                json!({"status":"manual","path":path})
            }
        })
        .await
        .map_err(Into::into);
    }
    if !matches!(action, "auto" | "check") {
        return Err("unknown update action".into());
    }
    let recent = cache
        .as_ref()
        .is_some_and(|c| (c.checked..c.checked.saturating_add(INTERVAL)).contains(&now));
    if action == "auto" && recent {
        match cached {
            None => return Ok(up_to_date),
            Some(pkg) if pkg.verify(&path).await.is_ok() => return Ok(ready(pkg)),
            _ => {}
        }
    }

    let client = github()?;
    let package = match latest(&client, &current).await {
        Ok(p) => p,
        Err(e) => {
            if action == "auto"
                && let Some(p) = cached
                && p.verify(&path).await.is_ok()
            {
                return Ok(ready(p));
            }
            return Err(e);
        }
    };
    let result = if let Some(pkg) = &package {
        if pkg.verify(&path).await.is_err() {
            pkg.download(&client, &path).await?;
        }
        ready(pkg)
    } else {
        let _ = std::fs::remove_file(&path);
        up_to_date
    };
    let file = NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(
        &file,
        &Cache {
            installed: current,
            checked: now,
            package,
        },
    )?;
    file.persist(metadata)?;
    Ok(result)
}

pub async fn run(paths: &AppPaths, action: &str, version: Option<&str>) -> CommandResult<Value> {
    if !supported() {
        return Err(CommandError::Invalid("no compatible Linux package".into()));
    }
    let current = Version::parse(APP_VERSION).map_err(|e| CommandError::Internal(e.to_string()))?;
    check(
        &paths.root().join("cache/updates"),
        current,
        action,
        version,
    )
    .await
    .map_err(|e| {
        tracing::warn!(error = %e, "Linux update failed");
        CommandError::Internal("Linux update failed".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, name: &str) -> Value {
        json!({
            "tag_name": format!("v{version}"), "draft": false, "prerelease": false,
            "assets": [{
                "name": format!("Kinora_{version}_{name}"), "state": "uploaded",
                "size": 20, "digest": format!("sha256:{}", "ab".repeat(32)),
                "browser_download_url": "https://example.invalid/anything"
            }]
        })
    }

    #[test]
    fn only_a_newer_public_desktop_package_from_kinora() {
        let mut draft = release("1.0.0", "amd64.deb");
        draft["draft"] = json!(true);
        let mut preview = release("2.0.0", "amd64.deb");
        preview["prerelease"] = json!(true);
        let feed = json!([
            preview,
            release("0.10.0", "amd64.deb"),
            release("0.9.9", "amd64.deb"),
            release("0.11.0", "arm64.deb"),
            release("1.0.0-rc.2", "amd64.deb"),
            draft
        ]);
        let current = Version::new(0, 9, 0);
        let package = select(serde_json::from_value(feed.clone()).unwrap(), &current)
            .unwrap()
            .unwrap();
        assert_eq!(
            package.url(),
            "https://github.com/felixarvid2/Kinora/releases/download/v0.10.0/Kinora_0.10.0_amd64.deb"
        );
        assert!(
            select(serde_json::from_value(feed).unwrap(), &package.version)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rejects_missing_hash_and_unsafe_sizes() {
        for (field, value) in [
            ("digest", Value::Null),
            ("digest", json!("sha256:bad")),
            ("size", json!(0)),
            ("size", json!(MAX_SIZE + 1)),
        ] {
            let mut item = release("1.0.0", "amd64.deb");
            item["assets"][0][field] = value;
            assert!(
                select(
                    serde_json::from_value(json!([item])).unwrap(),
                    &Version::new(0, 9, 0)
                )
                .is_err()
            );
        }
    }

    #[tokio::test]
    async fn cached_package_is_rechecked_before_handoff() -> Result<()> {
        if !Path::new("/usr/bin/dpkg-deb").is_file() {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("package");
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(root.join("DEBIAN"))?;
        // dpkg-deb requires this even under a restrictive umask.
        std::fs::set_permissions(root.join("DEBIAN"), std::fs::Permissions::from_mode(0o755))?;
        std::fs::write(
            root.join("DEBIAN/control"),
            "Package: kinora\nVersion: 1.0.0\nArchitecture: amd64\nMaintainer: Test <test@example.org>\nDescription: Update test\n",
        )?;
        let path = dir.path().join("Kinora_amd64.deb");
        let build = Command::new("/usr/bin/dpkg-deb")
            .arg("--build")
            .arg(root)
            .arg(&path)
            .output()
            .await?;
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let bytes = std::fs::read(&path)?;
        let mut pkg = Package {
            version: Version::new(1, 0, 0),
            size: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        };
        pkg.verify(&path).await?;
        pkg.version.patch = 1;
        assert!(pkg.verify(&path).await.is_err());
        pkg.version.patch = 0;
        let current = Version::new(0, 10, 0);
        let cache = Cache {
            installed: current.clone(),
            checked: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            package: Some(pkg),
        };
        std::fs::write(dir.path().join("release.json"), serde_json::to_vec(&cache)?)?;
        let result = check(dir.path(), current.clone(), "auto", None).await?;
        assert_eq!(result["version"], "1.0.0");
        assert!(
            check(dir.path(), current.clone(), "install", Some("1.0.1"))
                .await
                .is_err()
        );
        std::fs::write(&path, vec![0; bytes.len()])?;
        assert!(
            check(dir.path(), current, "install", Some("1.0.0"))
                .await
                .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    #[ignore = "downloads the latest Kinora .deb from GitHub without installing it"]
    async fn live_download() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let current = Version::new(0, 9, 0);
        let ready = check(dir.path(), current.clone(), "check", None).await?;
        assert_eq!(ready["status"], "ready");
        assert_eq!(check(dir.path(), current, "auto", None).await?, ready);
        println!("{ready}");
        Ok(())
    }
}
