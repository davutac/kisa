use std::fs;

use kisa_db::rusqlite::Connection;
use kisa_db::{DatabaseKey, PageCache, open_encrypted};

use crate::support::{number, test_file, texts};

const PLAINTEXT_HEADER: &[u8] = b"SQLite format 3\0";

fn key(byte: u8) -> DatabaseKey {
    DatabaseKey::from_bytes(&[byte; 32]).unwrap()
}

fn is_plaintext(path: &std::path::Path) -> bool {
    fs::read(path).unwrap().starts_with(PLAINTEXT_HEADER)
}

#[test]
fn creates_and_reopens_an_encrypted_database() {
    let file = test_file();
    let created = open_encrypted(&file.path, &key(1), PageCache::Writer).unwrap();
    assert_eq!(number(&created, "PRAGMA foreign_keys"), 1);
    created
        .execute_batch("CREATE TABLE examples (value TEXT); INSERT INTO examples VALUES ('Kisa');")
        .unwrap();
    created.close().unwrap();

    assert!(!is_plaintext(&file.path));

    let reopened = open_encrypted(&file.path, &key(1), PageCache::Reader).unwrap();
    assert_eq!(number(&reopened, "PRAGMA foreign_keys"), 1);
    assert_eq!(texts(&reopened, "PRAGMA journal_mode"), ["wal"]);
    assert_eq!(number(&reopened, "PRAGMA synchronous"), 1);
    assert_eq!(number(&reopened, "PRAGMA busy_timeout"), 5000);
    assert_eq!(number(&reopened, "PRAGMA cache_size"), -131_072);
    assert_eq!(texts(&reopened, "SELECT value FROM examples"), ["Kisa"]);
}

#[test]
fn encrypts_an_existing_plaintext_database_and_its_log() {
    let file = test_file();
    let plaintext = Connection::open(&file.path).unwrap();
    plaintext
        .query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .unwrap();
    plaintext
        .execute_batch(
            "CREATE TABLE examples (value TEXT); INSERT INTO examples VALUES ('migrated');",
        )
        .unwrap();

    // A crash leaves the rows only in the log, so they must come from there.
    let crashed = test_file();
    for (from, to) in [
        (file.path.clone(), crashed.path.clone()),
        (
            crate::support::write_ahead_log(&file.path),
            crate::support::write_ahead_log(&crashed.path),
        ),
    ] {
        fs::copy(from, to).unwrap();
    }
    assert!(is_plaintext(&crashed.path));

    let encrypted = open_encrypted(&crashed.path, &key(2), PageCache::Writer).unwrap();
    assert_eq!(number(&encrypted, "PRAGMA foreign_keys"), 1);
    assert_eq!(
        texts(&encrypted, "SELECT value FROM examples"),
        ["migrated"]
    );
    encrypted.close().unwrap();

    assert!(!is_plaintext(&crashed.path));
    let reopened = open_encrypted(&crashed.path, &key(2), PageCache::Writer).unwrap();
    assert_eq!(texts(&reopened, "SELECT value FROM examples"), ["migrated"]);
}

#[test]
fn leaves_a_plaintext_database_alone_while_something_else_uses_it() {
    let file = test_file();
    let other = Connection::open(&file.path).unwrap();
    other
        .query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .unwrap();
    other
        .execute_batch("CREATE TABLE examples (value TEXT); INSERT INTO examples VALUES ('kept');")
        .unwrap();

    assert!(open_encrypted(&file.path, &key(2), PageCache::Writer).is_err());

    assert_eq!(texts(&other, "SELECT value FROM examples"), ["kept"]);
    other.close().unwrap();
    assert!(is_plaintext(&file.path));
}

#[test]
fn rejects_a_wrong_key_without_changing_the_database() {
    let file = test_file();
    let created = open_encrypted(&file.path, &key(3), PageCache::Writer).unwrap();
    created
        .execute_batch("CREATE TABLE examples (value TEXT)")
        .unwrap();
    created.close().unwrap();
    let before = fs::read(&file.path).unwrap();

    let error = open_encrypted(&file.path, &key(4), PageCache::Writer).unwrap_err();
    assert!(error.to_string().contains("not a database"), "{error}");
    assert!(DatabaseKey::from_bytes(&[3; 31]).is_err());

    assert_eq!(fs::read(&file.path).unwrap(), before);
    open_encrypted(&file.path, &key(3), PageCache::Writer).unwrap();
}
