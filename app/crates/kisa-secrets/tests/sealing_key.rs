//! Losing the sealing key loses the mailbox's key and every sign-in, so what these hold is when a
//! key is made and, above all, when it is not.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use kisa_db::{PageCache, database_key_path, open_encrypted};
use kisa_secrets::{
    DatabaseKeyError, KeyStore, KeyStoreUnavailable, MemoryKeyStore, SealingKeyError, SecretSealer,
    SystemKeyStore, database_key,
};
use tempfile::TempDir;
use zeroize::Zeroizing;

fn profile() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let database = directory.path().join("database/mail.sqlite");
    fs::create_dir_all(directory.path().join("database")).expect("a database directory");

    (directory, database)
}

fn stored(store: &dyn KeyStore) -> Option<Vec<u8>> {
    store
        .read()
        .expect("the store is readable")
        .map(|key| key.to_vec())
}

/// A store that is locked, or refused by the user.
struct Locked;

impl KeyStore for Locked {
    fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, KeyStoreUnavailable> {
        Err(KeyStoreUnavailable)
    }

    fn write(&self, _: &[u8]) -> Result<(), KeyStoreUnavailable> {
        panic!("a locked store must not be written to");
    }
}

/// A store that says it kept the key and did not.
#[derive(Default)]
struct Forgetful(Mutex<usize>);

impl KeyStore for Forgetful {
    fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, KeyStoreUnavailable> {
        Ok(None)
    }

    fn write(&self, _: &[u8]) -> Result<(), KeyStoreUnavailable> {
        *self.0.lock().expect("not poisoned") += 1;

        Ok(())
    }
}

#[test]
fn the_first_start_makes_one_key_and_later_starts_reuse_it() {
    let (_directory, database) = profile();
    let store = MemoryKeyStore::default();

    let first = SecretSealer::unlock(&store, &database).expect("the first start");
    let key = stored(&store).expect("a key was kept");
    assert_eq!(key.len(), 32);
    assert_ne!(key, [0; 32]);

    let opening = database_key(&first, &database).expect("a database key");
    drop(open_encrypted(&database, &opening, PageCache::Writer).expect("a new database"));

    let second = SecretSealer::unlock(&store, &database).expect("a later start");
    assert_eq!(stored(&store), Some(key));

    let reopened = database_key(&second, &database).expect("the same key");
    assert_eq!(reopened.as_bytes(), opening.as_bytes());
    open_encrypted(&database, &reopened, PageCache::Writer).expect("the same database");
}

#[test]
fn a_missing_key_is_never_replaced_beside_saved_mail() {
    for left in ["mail.sqlite", "mail.sqlite.key", "mail.sqlite-wal"] {
        let (_directory, database) = profile();
        let store = MemoryKeyStore::default();
        let left = database.with_file_name(left);
        fs::write(&left, b"saved").expect("a file");

        let error = SecretSealer::unlock(&store, &database).expect_err("the key is gone");

        assert!(matches!(error, SealingKeyError::Missing), "{left:?}");
        assert_eq!(stored(&store), None, "{left:?}");
        assert_eq!(fs::read(&left).expect("the file"), b"saved");
    }
}

#[test]
fn a_locked_store_is_not_a_missing_key() {
    let (_directory, database) = profile();

    let error = SecretSealer::unlock(&Locked, &database).expect_err("the store is locked");

    assert!(matches!(error, SealingKeyError::Unavailable));
}

#[test]
fn a_store_that_does_not_keep_the_key_is_found_out_at_once() {
    let (_directory, database) = profile();
    let store = Forgetful::default();

    let error = SecretSealer::unlock(&store, &database).expect_err("the key was not kept");

    assert!(matches!(error, SealingKeyError::Unavailable));
    assert_eq!(*store.0.lock().expect("not poisoned"), 1);
    assert!(!database_key_path(&database).exists());
}

#[test]
fn a_damaged_key_is_refused_and_left_alone() {
    for damaged in [&b""[..], &[1; 31], &[1; 33]] {
        let (_directory, database) = profile();
        let store = MemoryKeyStore::default();
        store.write(damaged).expect("a key");

        let error = SecretSealer::unlock(&store, &database).expect_err("not a key");

        assert!(matches!(error, SealingKeyError::Invalid));
        assert_eq!(stored(&store).as_deref(), Some(damaged));
    }
}

#[test]
fn a_database_without_its_key_file_gets_no_new_key() {
    let (_directory, database) = profile();
    let store = MemoryKeyStore::default();
    let sealer = SecretSealer::unlock(&store, &database).expect("the first start");
    fs::write(&database, b"saved").expect("a database");

    let error = database_key(&sealer, &database).expect_err("no key file");

    assert!(matches!(error, DatabaseKeyError::Missing));
    assert!(!database_key_path(&database).exists());
}

#[test]
fn a_key_file_sealed_by_another_key_is_refused_and_left_alone() {
    let (_directory, database) = profile();
    let first = SecretSealer::unlock(&MemoryKeyStore::default(), &database).expect("a sealer");
    database_key(&first, &database).expect("a key file");
    let file = fs::read(database_key_path(&database)).expect("the key file");

    let store = MemoryKeyStore::default();
    store.write(&[7; 32]).expect("another key");
    let other = SecretSealer::unlock(&store, &database).expect("a sealer");

    assert!(matches!(
        database_key(&other, &database),
        Err(DatabaseKeyError::File(_))
    ));
    assert_eq!(
        fs::read(database_key_path(&database)).expect("the key file"),
        file
    );
}

/// Rune answers with a store in memory when told to, and the key would be gone at quit.
///
/// Runs itself in a process of its own, which is where the variable is set.
#[test]
fn a_store_in_memory_never_stands_in_for_the_systems() {
    const CHILD: &str = "KISA_SECRETS_TEST_CHILD";

    if std::env::var_os(CHILD).is_some() {
        let store = SystemKeyStore::new("email.kisa.never-written");
        assert_eq!(store.read(), Err(KeyStoreUnavailable));
        assert_eq!(store.write(&[1; 32]), Err(KeyStoreUnavailable));

        return;
    }

    let status = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "a_store_in_memory_never_stands_in_for_the_systems",
        ])
        .env(CHILD, "1")
        .env("RUNE_CREDENTIALS", "memory")
        .output()
        .expect("the test runs")
        .status;

    assert!(status.success());
}
