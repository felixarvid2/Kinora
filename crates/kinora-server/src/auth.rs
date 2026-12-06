//! Passwords, session tokens and sign-in throttling.
//!
//! - Passwords are hashed with Argon2id (19 MiB, 2 passes, 1 lane: the
//!   OWASP minimum) into PHC strings, so the parameters can be raised later
//!   without breaking old hashes.
//! - A session token is 32 random bytes, sent once to the client as
//!   base64url. The database keeps only its SHA-256 hash.
//! - Failed sign-ins are counted per client address and per user name; after
//!   [`MAX_FAILURES`] within [`WINDOW`], further attempts are refused until
//!   the window has passed. Unknown names cost the same Argon2 work as known
//!   ones, so timing does not tell which names exist.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

pub const MIN_PASSWORD_CHARS: usize = 8;
pub const MAX_PASSWORD_BYTES: usize = 1024;
pub const MAX_FAILURES: u32 = 5;
pub const WINDOW: Duration = Duration::from_secs(15 * 60);
/// How long a sign-in lasts.
pub const SESSION_SECS: i64 = 30 * 24 * 3600;

fn argon2() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(19 * 1024, 2, 1, None).expect("valid Argon2 parameters"),
    )
}

/// Reasons a new password is refused.
pub fn check_new_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "a password needs at least {MIN_PASSWORD_CHARS} characters"
        ));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err("the password is too long".into());
    }
    Ok(())
}

/// Hash a password into a PHC string. CPU-heavy: call from a blocking task.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Ok(argon2()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("cannot hash the password: {e}"))?
        .to_string())
}

/// Check a password against a PHC string (any Argon2 parameters).
/// CPU-heavy: call from a blocking task.
pub fn verify_password(password: &str, phc: &str) -> bool {
    if password.len() > MAX_PASSWORD_BYTES {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    argon2()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Spend the same work as a real check, for names that do not exist.
pub fn verify_nothing(password: &str) {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let phc = DUMMY.get_or_init(|| hash_password("not a real password").expect("hashing works"));
    let _ = verify_password(password, phc);
}

/// A new session token.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS random number generator works");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// What the database stores for a token.
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[derive(Debug, Clone, Copy)]
struct Failures {
    count: u32,
    first: Instant,
}

/// Counts failed sign-ins per address and per name.
#[derive(Default)]
pub struct Throttle {
    by_ip: Mutex<HashMap<IpAddr, Failures>>,
    by_name: Mutex<HashMap<String, Failures>>,
}

fn blocked<K: std::hash::Hash + Eq>(
    map: &Mutex<HashMap<K, Failures>>,
    key: &K,
    now: Instant,
) -> Option<Duration> {
    let map = map.lock().unwrap_or_else(|e| e.into_inner());
    let f = map.get(key)?;
    let elapsed = now.duration_since(f.first);
    (f.count >= MAX_FAILURES && elapsed < WINDOW).then(|| WINDOW - elapsed)
}

fn record<K: std::hash::Hash + Eq>(map: &Mutex<HashMap<K, Failures>>, key: K, now: Instant) {
    let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
    // Forget old entries so the map cannot grow without bound.
    if map.len() > 10_000 {
        map.retain(|_, f| now.duration_since(f.first) < WINDOW);
    }
    let f = map.entry(key).or_insert(Failures {
        count: 0,
        first: now,
    });
    if now.duration_since(f.first) >= WINDOW {
        *f = Failures {
            count: 0,
            first: now,
        };
    }
    f.count += 1;
}

impl Throttle {
    /// How long to wait before `ip` may try `name` again, if it must.
    pub fn retry_after(&self, ip: IpAddr, name: &str) -> Option<Duration> {
        let now = Instant::now();
        let a = blocked(&self.by_ip, &ip, now);
        let b = blocked(&self.by_name, &name.to_lowercase(), now);
        a.max(b)
    }

    pub fn failed(&self, ip: IpAddr, name: &str) {
        let now = Instant::now();
        record(&self.by_ip, ip, now);
        record(&self.by_name, name.to_lowercase(), now);
    }

    pub fn succeeded(&self, ip: IpAddr, name: &str) {
        self.by_ip
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&ip);
        self.by_name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&name.to_lowercase());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_round_trip_with_argon2id() {
        let phc = hash_password("correct horse battery").unwrap();
        assert!(phc.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{phc}");
        assert!(verify_password("correct horse battery", &phc));
        assert!(!verify_password("correct horse batterY", &phc));
        assert!(!verify_password("x", "not a hash"));
        assert_ne!(
            phc,
            hash_password("correct horse battery").unwrap(),
            "salted"
        );
    }

    #[test]
    fn new_passwords_have_a_minimum_length() {
        assert!(check_new_password("short").is_err());
        assert!(check_new_password("long enough").is_ok());
        assert!(check_new_password(&"x".repeat(MAX_PASSWORD_BYTES + 1)).is_err());
    }

    #[test]
    fn tokens_are_random_and_stored_hashed() {
        let a = new_token();
        assert_eq!(a.len(), 43);
        assert_ne!(a, new_token());
        assert_eq!(token_hash(&a).len(), 32);
        assert_ne!(token_hash(&a), a.as_bytes());
    }

    #[test]
    fn repeated_failures_are_throttled_per_address_and_name() {
        let t = Throttle::default();
        let ip: IpAddr = "192.168.1.9".parse().unwrap();
        let other: IpAddr = "192.168.1.10".parse().unwrap();
        for _ in 0..MAX_FAILURES - 1 {
            t.failed(ip, "Ada");
        }
        assert!(t.retry_after(ip, "ada").is_none());
        t.failed(ip, "Ada");
        assert!(t.retry_after(ip, "bob").is_some(), "the address is blocked");
        assert!(t.retry_after(other, "ADA").is_some(), "the name is blocked");
        assert!(t.retry_after(other, "bob").is_none());
        t.succeeded(ip, "ada");
        assert!(t.retry_after(ip, "ada").is_none());
    }
}
