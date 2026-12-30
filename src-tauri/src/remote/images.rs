//! Only disposable copies from a paired server. Never trim selected
//! library artwork, downloads, the network mirror or files being written.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime};
use tokio::sync::OnceCell;

#[derive(Default)]
pub(super) struct Images {
    pending: Mutex<HashMap<PathBuf, Weak<OnceCell<bool>>>>,
}

impl Images {
    // The title page, Continue watching and a library page may all request
    // the same poster. One writer owns the corresponding .part file.
    pub(super) fn request(&self, path: &Path) -> Arc<OnceCell<bool>> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cell) = pending.get(path).and_then(Weak::upgrade) {
            return cell;
        }
        pending.retain(|_, value| value.strong_count() > 0);
        let cell = Arc::new(OnceCell::new());
        pending.insert(path.to_owned(), Arc::downgrade(&cell));
        cell
    }
}

fn generated(name: &str) -> bool {
    let mut parts = name.split('-');
    matches!(parts.next(), Some(id) if id.parse::<u64>().is_ok())
        && matches!(parts.next(), Some("poster" | "backdrop"))
        && matches!(parts.next(), Some(hash) if hash.len() == 8 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
        && parts.next().is_none()
}

pub(super) fn trim(dir: &Path, visible: &HashSet<String>) {
    trim_to(dir, visible, 1024, 128 * 1024 * 1024);
}

fn trim_to(dir: &Path, visible: &HashSet<String>, count: usize, bytes: u64) {
    if dir.is_symlink() || dir.parent().is_some_and(Path::is_symlink) {
        return;
    }
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    let mut images = Vec::new();
    for file in files.flatten() {
        let Ok(name) = file.file_name().into_string() else {
            continue;
        };
        if !generated(&name) {
            continue;
        }
        // DirEntry::metadata does not follow symlinks.
        let Ok(meta) = file.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        images.push((visible.contains(&name), modified, meta.len(), file.path()));
    }
    images.sort_unstable_by(|a, b| b.cmp(a));
    let now = SystemTime::now();
    let mut total = 0u64;
    let mut retained = 0;
    for (active, modified, size, path) in images {
        let stale = now
            .duration_since(modified)
            .is_ok_and(|age| age > Duration::from_secs(30 * 86400));
        // Let this listing finish showing its images. When it alone is
        // over budget the next listing can evict the previous page.
        if !active && (stale || retained >= count || total.saturating_add(size) > bytes) {
            let _ = std::fs::remove_file(path);
        } else {
            total = total.saturating_add(size);
            retained += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_views_share_work_and_a_later_visit_can_retry() {
        let cache = Images::default();
        let path = Path::new("one/1-poster-0123abcd");
        let a = cache.request(path);
        let b = cache.request(path);
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(
            &a,
            &cache.request(Path::new("two/1-poster-0123abcd"))
        ));
        a.set(false).unwrap();
        assert!(!*b.get_or_init(|| async { true }).await);
        drop((a, b));
        assert!(cache.request(path).get().is_none());
    }

    #[test]
    fn only_trim_complete_server_images_outside_the_visible_page() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let visible = "12-poster-11223344";
        let stale = "13-backdrop-012345ab";
        let other = "14-poster-0333af54";
        let pending = "15-poster-11112222.part";
        for name in [visible, stale, other, pending, "poster.jpg"] {
            std::fs::write(dir.join(name), b"123").unwrap();
        }
        std::fs::File::options()
            .write(true)
            .open(dir.join(stale))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(31 * 86400))
            .unwrap();
        let page = HashSet::from([visible.to_owned()]);
        trim_to(dir, &page, 3, 10);
        assert!(!dir.join(stale).exists());
        assert!(dir.join(other).is_file());
        trim_to(dir, &page, 2, 5);
        assert!(!dir.join(other).exists());
        std::fs::write(dir.join(other), b"123").unwrap();
        trim_to(dir, &page, 1, 100);
        assert!(!dir.join(other).exists());
        for name in [visible, pending, "poster.jpg"] {
            assert!(dir.join(name).is_file());
        }
    }
}
