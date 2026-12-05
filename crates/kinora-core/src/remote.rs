//! Reading library folders that are not on a local disk (SMB shares). The
//! library scanner walks such folders through [`RemoteFs`]; the desktop app
//! implements it with its network client. Locations are URIs such as
//! `smb://nas/media/Movies/Heat (1995)/Heat.mkv`.

use std::future::Future;
use std::pin::Pin;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One file or folder in a remote listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: Option<i64>,
}

pub trait RemoteFs: Send + Sync {
    /// The entries directly inside the folder `uri`.
    fn list<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<Vec<RemoteEntry>>>;
    /// The whole file `uri`; fails when it is larger than `limit` bytes.
    fn read<'a>(&'a self, uri: &'a str, limit: u64) -> BoxFuture<'a, std::io::Result<Vec<u8>>>;
    /// A URL ffprobe, ffmpeg and mpv can open to read `uri`.
    fn stream_url<'a>(&'a self, uri: &'a str) -> BoxFuture<'a, std::io::Result<String>>;
}

impl std::fmt::Debug for dyn RemoteFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RemoteFs")
    }
}

/// Whether a library folder or file path is a URI (`scheme://…`) rather
/// than a local path.
pub fn is_remote(path: &str) -> bool {
    path.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// `base` and `name` joined with a single `/`.
pub fn join_uri(base: &str, name: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        name.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_uris_from_paths() {
        assert!(is_remote("smb://nas/media"));
        assert!(!is_remote("/home/me/Movies"));
        assert!(!is_remote(r"C:\Movies"));
        assert_eq!(
            join_uri("smb://nas/media/", "/Movies"),
            "smb://nas/media/Movies"
        );
    }
}
