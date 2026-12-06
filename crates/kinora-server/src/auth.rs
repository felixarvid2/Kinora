//! Passwords, session tokens and sign-in throttling.
//!
//! - Passwords are hashed with Argon2id (19 MiB, 2 passes, 1 lane: the
//!   OWASP minimum) into PHC strings, so the parameters can be raised later
//!   without breaking old hashes.
//! - A session token is 32 random bytes, sent once to the client as
//!   base64url. The database keeps only its SHA-256 hash.
//! - Failed sign-ins are counted per client address and per user name; after
//!   [`MAX_FAILURES`] for a name (or [`MAX_ADDRESS_FAILURES`] from an
//!   address) within [`WINDOW`], further attempts are refused until the
//!   window has passed. Attempts still being checked count too, so a burst
//!   of parallel guesses gets no further than guesses one at a time.
//!   Unknown names cost the same Argon2 work as known ones, so timing does
//!   not tell which names exist.
//! - The server runs only a few Argon2 checks at once (see
//!   `AppState::hashing`), so parallel sign-ins cannot exhaust its memory.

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
/// Failed checks per name within [`WINDOW`].
pub const MAX_FAILURES: u32 = 5;
/// Failed checks per client address (IPv6: per /64) within [`WINDOW`].
pub const MAX_ADDRESS_FAILURES: u32 = 10;
/// Keys each throttle table holds at most.
pub const MAX_ENTRIES: usize = 10_000;
/// Longest user name (as when accounts are created).
pub const MAX_NAME_CHARS: usize = 64;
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
struct Count {
    failures: u32,
    /// Attempts being checked right now; they count against the limit, so
    /// a burst cannot slip past it while Argon2 runs.
    in_flight: u32,
    first: Instant,
}

impl Count {
    fn new(now: Instant) -> Self {
        Self {
            failures: 0,
            in_flight: 0,
            first: now,
        }
    }

    fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.first) >= WINDOW
    }

    fn idle(&self) -> bool {
        self.failures == 0 && self.in_flight == 0
    }
}

/// Why an attempt may not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Too many failures (or attempts under way); try again after this.
    Wait(Duration),
    /// The throttle's tables are full: the server is under attack.
    Full,
}

#[derive(Default)]
struct Counts {
    by_address: HashMap<IpAddr, Count>,
    by_name: HashMap<String, Count>,
}

/// Counts failed sign-ins (and password checks) per client address and
/// per name. IPv6 addresses are counted per /64, which one machine can
/// easily rotate through. A success clears the name's failures but not the
/// address's, so an account holder cannot clear the guesses they spread
/// across other names. The tables hold at most [`MAX_ENTRIES`] keys each.
#[derive(Default)]
pub struct Throttle {
    counts: Mutex<Counts>,
}

/// One sign-in being checked. Report how it went with [`Attempt::failed`]
/// or [`Attempt::succeeded`]; dropped without either (a database error, a
/// client that went away), it only stops counting as under way.
pub struct Attempt<'a> {
    throttle: &'a Throttle,
    address: IpAddr,
    name: String,
    done: bool,
}

/// The throttle key of an address: IPv4 as is (also when mapped into
/// IPv6), IPv6 by its /64 prefix.
pub fn address_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
    }
}

fn check<K: std::hash::Hash + Eq + Clone>(
    map: &mut HashMap<K, Count>,
    key: &K,
    limit: u32,
    now: Instant,
) -> Result<(), Refused> {
    if let Some(c) = map.get_mut(key) {
        if c.expired(now) {
            c.failures = 0;
            c.first = now;
        }
        if c.failures >= limit {
            return Err(Refused::Wait(WINDOW - now.duration_since(c.first)));
        }
        if c.failures + c.in_flight >= limit {
            // The attempts under way decide; ask again shortly.
            return Err(Refused::Wait(Duration::from_secs(1)));
        }
        return Ok(());
    }
    if map.len() >= MAX_ENTRIES {
        map.retain(|_, c| c.in_flight > 0 || (c.failures > 0 && !c.expired(now)));
        if map.len() >= MAX_ENTRIES {
            return Err(Refused::Full);
        }
    }
    Ok(())
}

fn settle<K: std::hash::Hash + Eq>(
    map: &mut HashMap<K, Count>,
    key: &K,
    change: impl FnOnce(&mut Count),
) {
    if let Some(c) = map.get_mut(key) {
        c.in_flight = c.in_flight.saturating_sub(1);
        change(c);
        if c.idle() {
            map.remove(key);
        }
    }
}

impl Throttle {
    fn lock(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.counts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start checking a password for `name` from `ip`, unless too many
    /// failures or attempts under way forbid it.
    pub fn begin(&self, ip: IpAddr, name: &str) -> Result<Attempt<'_>, Refused> {
        let now = Instant::now();
        let address = address_key(ip);
        let name = name.to_lowercase();
        let mut counts = self.lock();
        let Counts {
            by_address,
            by_name,
        } = &mut *counts;
        let a = check(by_address, &address, MAX_ADDRESS_FAILURES, now);
        let b = check(by_name, &name, MAX_FAILURES, now);
        match (a, b) {
            (Err(Refused::Full), _) | (_, Err(Refused::Full)) => return Err(Refused::Full),
            (Err(Refused::Wait(x)), Err(Refused::Wait(y))) => return Err(Refused::Wait(x.max(y))),
            (Err(e), _) | (_, Err(e)) => return Err(e),
            _ => {}
        }
        by_address
            .entry(address)
            .or_insert(Count::new(now))
            .in_flight += 1;
        by_name
            .entry(name.clone())
            .or_insert(Count::new(now))
            .in_flight += 1;
        Ok(Attempt {
            throttle: self,
            address,
            name,
            done: false,
        })
    }
}

impl Attempt<'_> {
    pub fn failed(mut self) {
        self.done = true;
        let mut counts = self.throttle.lock();
        settle(&mut counts.by_address, &self.address, |c| c.failures += 1);
        settle(&mut counts.by_name, &self.name, |c| c.failures += 1);
    }

    pub fn succeeded(mut self) {
        self.done = true;
        let mut counts = self.throttle.lock();
        settle(&mut counts.by_address, &self.address, |_| {});
        settle(&mut counts.by_name, &self.name, |c| c.failures = 0);
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if !self.done {
            let mut counts = self.throttle.lock();
            settle(&mut counts.by_address, &self.address, |_| {});
            settle(&mut counts.by_name, &self.name, |_| {});
        }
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
            t.begin(ip, "Ada").unwrap().failed();
        }
        assert!(t.begin(ip, "ada").is_ok());
        t.begin(ip, "Ada").unwrap().failed();
        assert!(t.begin(other, "ADA").is_err(), "the name is blocked");
        assert!(t.begin(other, "bob").is_ok());
        // The address may try other names up to its own, higher limit.
        for i in 0..MAX_ADDRESS_FAILURES - MAX_FAILURES {
            t.begin(ip, &format!("name{i}")).unwrap().failed();
        }
        assert!(
            matches!(t.begin(ip, "bob"), Err(Refused::Wait(w)) if w > Duration::from_secs(60)),
            "the address is blocked"
        );
    }

    #[test]
    fn attempts_under_way_count_against_the_limit() {
        let t = Throttle::default();
        let ip: IpAddr = "10.0.0.2".parse().unwrap();
        let running: Vec<_> = (0..MAX_FAILURES)
            .map(|_| t.begin(ip, "ada").unwrap())
            .collect();
        assert_eq!(
            t.begin(ip, "ada").err(),
            Some(Refused::Wait(Duration::from_secs(1))),
            "a burst cannot start more checks than the limit"
        );
        drop(running);
        assert!(t.begin(ip, "ada").is_ok(), "abandoned attempts free up");
    }

    #[test]
    fn own_sign_in_does_not_clear_the_address() {
        let t = Throttle::default();
        let ip: IpAddr = "10.0.0.3".parse().unwrap();
        for i in 0..MAX_ADDRESS_FAILURES - 1 {
            t.begin(ip, &format!("victim{}", i % 3)).unwrap().failed();
        }
        t.begin(ip, "me").unwrap().succeeded();
        t.begin(ip, "victim9").unwrap().failed();
        assert!(t.begin(ip, "victim10").is_err());
    }

    #[test]
    fn ipv6_addresses_count_per_prefix() {
        let t = Throttle::default();
        for i in 0..MAX_ADDRESS_FAILURES {
            let ip: IpAddr = format!("2001:db8:1:2::{:x}", i + 1).parse().unwrap();
            t.begin(ip, &format!("n{i}")).unwrap().failed();
        }
        let same: IpAddr = "2001:db8:1:2:ffff::1".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert!(t.begin(same, "x").is_err());
        assert!(t.begin(other, "x").is_ok());
        assert_eq!(
            address_key("::ffff:192.168.1.2".parse().unwrap()),
            "192.168.1.2".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn the_tables_are_capped() {
        let t = Throttle::default();
        {
            let mut c = t.lock();
            let now = Instant::now();
            for i in 0..MAX_ENTRIES {
                c.by_name.insert(
                    format!("n{i}"),
                    Count {
                        failures: 1,
                        in_flight: 0,
                        first: now,
                    },
                );
            }
        }
        let ip: IpAddr = "10.0.0.4".parse().unwrap();
        assert_eq!(t.begin(ip, "new name").err(), Some(Refused::Full));
        assert!(t.begin(ip, "n1").is_ok(), "known names still work");
    }
}
