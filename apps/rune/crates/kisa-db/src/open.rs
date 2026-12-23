use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::cipher;
use crate::key::DatabaseKey;

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// The ciphers' settings, which are part of the file format: any other value
/// makes an existing database unreadable.
const CIPHER_PRAGMAS: [&str; 4] = [
    "cipher = 'chacha20'",
    "legacy = 0",
    "kdf_iter = 64007",
    "plaintext_header_size = 0",
];

/// How many SQLite statements each connection keeps prepared.
const STATEMENT_CACHE_SIZE: usize = 200;

/// The page cache limit. A mail cache with bodies runs to hundreds of
/// megabytes, and each page read again after it left the cache is decrypted
/// again, so the connection that serves search gets the larger one. SQLite
/// fills it only as pages are read: a small mailbox never reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageCache {
    /// 128 MiB, what the TypeScript app gives its single connection.
    Reader,
    /// 32 MiB.
    Writer,
}

impl PageCache {
    fn kib(self) -> u32 {
        match self {
            Self::Reader => 128 * 1024,
            Self::Writer => 32 * 1024,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Another connection holds a plaintext database in WAL mode, so it cannot
    /// be encrypted now. Nothing was changed.
    #[error("The database is in use and cannot be encrypted")]
    InUse,
}

/// Runs a pragma and reads whatever it returns to the end: many of them answer
/// with a row, which SQLite would otherwise report as an unfinished statement.
/// The first column of the first row comes back as text.
fn pragma(connection: &Connection, pragma: &str) -> rusqlite::Result<Option<String>> {
    let mut statement = connection.prepare(&format!("PRAGMA {pragma}"))?;
    let mut rows = statement.query([])?;
    let mut answer = None;

    while let Some(row) = rows.next()? {
        if answer.is_none() {
            answer = match row.get_ref(0)? {
                rusqlite::types::ValueRef::Text(text) => {
                    Some(String::from_utf8_lossy(text).into_owned())
                }
                _ => None,
            };
        }
    }

    Ok(answer)
}

fn has_plaintext_header(path: &Path) -> io::Result<bool> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };

    let mut header = Vec::with_capacity(SQLITE_HEADER.len());
    file.take(SQLITE_HEADER.len() as u64)
        .read_to_end(&mut header)?;

    Ok(header == SQLITE_HEADER)
}

fn configure_cipher(connection: &Connection) -> rusqlite::Result<()> {
    for setting in CIPHER_PRAGMAS {
        pragma(connection, setting)?;
    }

    Ok(())
}

fn close(connection: Connection) -> rusqlite::Result<()> {
    connection.close().map_err(|(_, error)| error)
}

/// Leaves WAL first: the cipher library refuses to encrypt a plaintext database
/// in that mode.
fn encrypt_plaintext_database(path: &Path, key: &DatabaseKey) -> Result<(), OpenError> {
    let connection = Connection::open_with_flags(path, open_flags())?;
    pragma(&connection, "foreign_keys = ON")?;
    pragma(&connection, "wal_checkpoint(TRUNCATE)")?;

    if pragma(&connection, "journal_mode = DELETE")?.as_deref() != Some("delete") {
        return Err(OpenError::InUse);
    }

    configure_cipher(&connection)?;
    cipher::change_key(&connection, key)?;

    Ok(close(connection)?)
}

fn open_flags() -> OpenFlags {
    // Without SQLITE_OPEN_URI, so a path is only ever a path.
    OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

/// Opens the encrypted database, creating it when there is no file and first
/// encrypting it in place when an old build left it in plaintext. The order of
/// the steps matters: cipher settings before the key, and the key proven by a
/// read before anything that could write.
///
/// WAL is what lets one connection write while another reads. `NORMAL`
/// synchronous is its usual companion: durable across an app crash, with only
/// the last transactions at risk on power loss, which suits a cache that can be
/// fetched again. What cannot is written with [`crate::Db::write_durably`], and
/// `fullfsync` has macOS wait for the drive itself then.
///
/// Derives the key and may encrypt a whole file, so call it off the UI thread.
pub fn open_encrypted(
    path: &Path,
    key: &DatabaseKey,
    page_cache: PageCache,
) -> Result<Connection, OpenError> {
    if has_plaintext_header(path)? {
        encrypt_plaintext_database(path, key)?;
    }

    let connection = Connection::open_with_flags(path, open_flags())?;
    configure_cipher(&connection)?;
    cipher::set_key(&connection, key)?;
    connection.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;

    pragma(&connection, "foreign_keys = ON")?;
    pragma(&connection, "journal_mode = WAL")?;
    pragma(&connection, "synchronous = NORMAL")?;
    pragma(&connection, "fullfsync = ON")?;
    pragma(&connection, "busy_timeout = 5000")?;
    pragma(&connection, &format!("cache_size = -{}", page_cache.kib()))?;
    connection.set_prepared_statement_cache_capacity(STATEMENT_CACHE_SIZE);

    Ok(connection)
}

/// The reading half of [`crate::Db`]: a connection SQLite itself keeps from
/// changing anything.
pub(crate) fn open_reader(path: &Path, key: &DatabaseKey) -> Result<Connection, OpenError> {
    let connection = open_encrypted(path, key, PageCache::Reader)?;
    pragma(&connection, "query_only = ON")?;

    Ok(connection)
}
