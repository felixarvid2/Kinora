//! Passwords for network sources. They are kept in the OS keychain
//! (Keychain on macOS, Credential Manager on Windows, the Secret Service on
//! Linux); the database stores only the entry's name (`credential_ref`).

use std::collections::HashMap;
use std::sync::Mutex;

use crate::{NetworkError, Result};

/// The service name entries are stored under.
pub const SERVICE: &str = "Kinora";

pub trait CredentialStore: Send + Sync {
    fn set(&self, reference: &str, password: &str) -> Result<()>;
    /// `None` when there is no entry.
    fn get(&self, reference: &str) -> Result<Option<String>>;
    fn delete(&self, reference: &str) -> Result<()>;
}

/// The operating system's keychain.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

fn entry(reference: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, reference).map_err(|e| NetworkError::Keychain(e.to_string()))
}

impl CredentialStore for KeyringStore {
    fn set(&self, reference: &str, password: &str) -> Result<()> {
        entry(reference)?
            .set_password(password)
            .map_err(|e| NetworkError::Keychain(e.to_string()))
    }

    fn get(&self, reference: &str) -> Result<Option<String>> {
        match entry(reference)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(NetworkError::Keychain(e.to_string())),
        }
    }

    fn delete(&self, reference: &str) -> Result<()> {
        match entry(reference)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(NetworkError::Keychain(e.to_string())),
        }
    }
}

/// An in-memory store, for tests.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl CredentialStore for MemoryStore {
    fn set(&self, reference: &str, password: &str) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .insert(reference.into(), password.into());
        Ok(())
    }

    fn get(&self, reference: &str) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(reference).cloned())
    }

    fn delete(&self, reference: &str) -> Result<()> {
        self.0.lock().unwrap().remove(reference);
        Ok(())
    }
}

/// A fresh, unguessable reference for a new keychain entry.
pub fn new_reference() -> String {
    format!("network-source-{}", crate::proxy::random_hex(12))
}
