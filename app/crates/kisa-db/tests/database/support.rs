use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use kisa_db::rusqlite::types::Value;
use kisa_db::rusqlite::{Connection, params};
use kisa_db::{DatabaseKey, PageCache, open_encrypted};
use tempfile::TempDir;

/// Made up. The files in `tests/fixtures` are encrypted with it.
pub fn dummy_key() -> DatabaseKey {
    let bytes: Vec<u8> = (0..32u32).map(|index| (index * 7 + 3) as u8).collect();
    DatabaseKey::from_bytes(&bytes).unwrap()
}

pub struct TestFile {
    pub path: PathBuf,
    _directory: TempDir,
}

pub fn test_file() -> TestFile {
    let directory = tempfile::tempdir().unwrap();

    TestFile {
        path: directory.path().join("mail.sqlite"),
        _directory: directory,
    }
}

pub fn open(path: &Path) -> Connection {
    open_encrypted(path, &dummy_key(), PageCache::Writer).unwrap()
}

pub fn write_ahead_log(path: &Path) -> PathBuf {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    log.into()
}

/// Every row of a query, for comparing whole tables.
pub fn rows(connection: &Connection, sql: &str) -> Vec<Vec<Value>> {
    let mut statement = connection.prepare(sql).unwrap();
    let columns = statement.column_count();

    statement
        .query_map([], |row| {
            (0..columns).map(|column| row.get(column)).collect()
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The first column of every row, as text.
pub fn texts(connection: &Connection, sql: &str) -> Vec<String> {
    connection
        .prepare(sql)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

pub fn number(connection: &Connection, sql: &str) -> i64 {
    connection.query_row(sql, [], |row| row.get(0)).unwrap()
}

pub fn insert_message(connection: &Connection, id: &str, subject: &str, body: &str) {
    connection
        .execute(
            "INSERT INTO mail_messages (account_id, bcc_addresses, body_text,
               cc_addresses, from_address, is_draft, is_starred, is_unread, label_ids,
               message_id, received_at, size, subject, thread_id, to_addresses,
               updated_at)
             VALUES ('a@example.com', '[]', ?1, '[]', 'sender@example.com', 0, 0, 1,
               '[\"INBOX\"]', ?2, 1, 1, ?3, 't', '[]', 1)",
            params![body, id, subject],
        )
        .unwrap();
}

/// The ids of the messages a full-text search finds.
pub fn matches(connection: &Connection, term: &str) -> Vec<String> {
    connection
        .prepare(
            "SELECT m.message_id FROM mail_messages_fts f
             JOIN mail_messages m ON m.rowid = f.rowid
             WHERE mail_messages_fts MATCH ?1 ORDER BY m.message_id",
        )
        .unwrap()
        .query_map([term], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Fails if the full-text index and the rows it names disagree.
pub fn check_search_index(connection: &Connection) {
    connection
        .execute(
            "INSERT INTO mail_messages_fts(mail_messages_fts, rank) VALUES ('integrity-check', 1)",
            [],
        )
        .unwrap();
}

/// Polls once, which is what hands a job to its queue.
pub fn start<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
