//! The real OS keychain. Opt-in, because it needs an unlocked keychain
//! (on Linux a Secret Service such as gnome-keyring): set
//! `KINORA_TEST_KEYCHAIN=1` to run it.

use kinora_network::{CredentialStore, KeyringStore, new_reference};

#[test]
fn passwords_round_trip_through_the_os_keychain() {
    if std::env::var_os("KINORA_TEST_KEYCHAIN").is_none() {
        eprintln!("skipped: set KINORA_TEST_KEYCHAIN=1 to use the OS keychain");
        return;
    }
    let store = KeyringStore;
    let r = new_reference();
    assert_eq!(store.get(&r).unwrap(), None);
    store.set(&r, "s3cret pässword").unwrap();
    assert_eq!(store.get(&r).unwrap().as_deref(), Some("s3cret pässword"));
    store.set(&r, "changed").unwrap();
    assert_eq!(store.get(&r).unwrap().as_deref(), Some("changed"));
    store.delete(&r).unwrap();
    assert_eq!(store.get(&r).unwrap(), None);
    // Deleting twice is fine.
    store.delete(&r).unwrap();
}
