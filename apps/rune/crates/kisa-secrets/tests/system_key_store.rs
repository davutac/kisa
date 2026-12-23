//! The real credential store, which no automatic run may touch. Run it by hand on each system:
//!
//!   cargo test -p kisa-secrets --test system_key_store -- --ignored
//!
//! It adds one item named "email.kisa.throwaway-test" to your login keychain and removes it again.
//! macOS may ask for permission; allow it. Also try it with the keychain locked: it must fail with
//! `KeyStoreUnavailable`, never answer that there is no key.

use kisa_secrets::{KeyStore, SystemKeyStore};
use rune_shell::credentials::Credentials;

const SERVICE: &str = "email.kisa.throwaway-test";

fn remove() {
    Credentials::system()
        .delete(SERVICE)
        .expect("the throwaway item can be removed");
}

/// Removes the item however the test ends.
struct Cleanup;

impl Drop for Cleanup {
    fn drop(&mut self) {
        // Already removed, unless the test failed. Failing again here would hide why.
        let _ = Credentials::system().delete(SERVICE);
    }
}

#[test]
#[ignore = "adds a throwaway item to the real credential store"]
fn the_system_store_keeps_a_key() {
    remove();
    let _cleanup = Cleanup;
    let store = SystemKeyStore::new(SERVICE);
    let read = || {
        SystemKeyStore::new(SERVICE)
            .read()
            .expect("the store is readable")
            .map(|key| key.to_vec())
    };

    assert_eq!(read(), None);

    // Every byte value, among them zeros, which a store of text would cut the key at.
    for key in [[0; 32], [255; 32], std::array::from_fn(|index| index as u8)] {
        store.write(&key).expect("the store is writable");
        assert_eq!(read().as_deref(), Some(&key[..]));
    }

    remove();
    assert_eq!(read(), None);
}
