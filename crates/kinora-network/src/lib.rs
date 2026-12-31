//! Network sources for Kinora.
//!
//! SMB shares are reached with a pure-Rust SMB2/3 client ([`smb2`]), so no
//! OS mount or `libsmbclient` is needed and the same code runs on Windows,
//! macOS and Linux. The player gets files through [`proxy::StreamProxy`],
//! a range-request HTTP server bound to `127.0.0.1` that only answers URLs
//! carrying its random token. WebDAV folders ([`dav`]) are read over HTTP
//! with `PROPFIND` and ranged `GET`, through the same proxy. DLNA/UPnP media
//! servers ([`dlna`]) are found with SSDP and browsed through their
//! ContentDirectory service; mpv plays their HTTP URLs directly. Passwords live in the OS keychain
//! ([`creds`]); the database only names the keychain entry.

pub mod creds;
pub mod dav;
pub mod debrid;
pub mod dlna;
pub mod fs;
pub mod kinora;
pub mod location;
pub mod proxy;
pub mod segments;
pub mod server_proxy;
pub mod shares;
pub mod smb;
pub mod stremio;
pub mod tracking;
pub mod translation;

#[cfg(target_os = "android")]
pub use creds::provide_store;
pub use creds::{CredentialStore, KeyringStore, MemoryStore, new_reference};
pub use dav::{DavLocation, DavPool, DavSource};
pub use dlna::{DlnaClient, DlnaEntry, DlnaServer};
pub use fs::NetworkFs;
pub use kinora::{ServerClient, SignedIn, Transfer};
pub use location::SmbLocation;
pub use proxy::{Pools, StreamProxy, Ticket};
pub use server_proxy::ServerProxy;
pub use shares::{SavedShare, ShareAddr, Shares};
pub use smb::{Entry, SmbPool, SmbSource};

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("invalid address: {0}")]
    InvalidAddress(String),
    #[error("the server refused the user name or password")]
    AuthFailed,
    #[error("no access: {0}")]
    AccessDenied(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("the server cannot be reached: {0}")]
    Unreachable(String),
    #[error("keychain: {0}")]
    Keychain(String),
    #[error("SMB: {0}")]
    Smb(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, NetworkError>;

impl From<smb2::Error> for NetworkError {
    fn from(e: smb2::Error) -> Self {
        use smb2::ErrorKind as K;
        match e.kind() {
            K::AuthRequired | K::SigningRequired => NetworkError::AuthFailed,
            K::AccessDenied => NetworkError::AccessDenied(e.to_string()),
            K::NotFound => NetworkError::NotFound(e.to_string()),
            K::ConnectionLost | K::TimedOut => NetworkError::Unreachable(e.to_string()),
            _ => NetworkError::Smb(e.to_string()),
        }
    }
}

/// Whether an address is for a WebDAV share (`http(s)://`) rather than SMB.
pub fn is_dav_address(uri: &str) -> bool {
    let l = uri.trim_start().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

// Share idle TLS connections only within one HTTP policy. Credentials belong
// on requests, never in the pooled client's default headers. If TLS setup
// fails, a later attempt can still create the client.
fn pooled_client(
    pool: &std::sync::OnceLock<reqwest::Client>,
    build: impl FnOnce() -> reqwest::Result<reqwest::Client>,
) -> reqwest::Result<reqwest::Client> {
    if let Some(client) = pool.get() {
        return Ok(client.clone());
    }
    let client = build()?;
    Ok(pool.get_or_init(|| client).clone())
}
