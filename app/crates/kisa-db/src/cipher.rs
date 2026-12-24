//! The two SQLite3 Multiple Ciphers calls that `rusqlite` does not wrap. This
//! is the only unsafe code in the crate.
#![allow(unsafe_code)]

use std::ffi::{c_int, c_void};

use rusqlite::{Connection, ffi};

use crate::key::DatabaseKey;

unsafe extern "C" {
    fn sqlite3_key(db: *mut ffi::sqlite3, key: *const c_void, length: c_int) -> c_int;
    fn sqlite3_rekey(db: *mut ffi::sqlite3, key: *const c_void, length: c_int) -> c_int;
}

type KeyFunction = unsafe extern "C" fn(*mut ffi::sqlite3, *const c_void, c_int) -> c_int;

fn call(function: KeyFunction, connection: &Connection, key: &DatabaseKey) -> rusqlite::Result<()> {
    let bytes = key.as_bytes();
    // SAFETY: the handle belongs to an open connection borrowed for the whole
    // call, and SQLite reads exactly the 32 bytes a `DatabaseKey` always has
    // without keeping the pointer.
    let code = unsafe {
        function(
            connection.handle(),
            bytes.as_ptr().cast(),
            bytes.len() as c_int,
        )
    };

    if code == ffi::SQLITE_OK {
        Ok(())
    } else {
        Err(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None))
    }
}

/// Sets the key an encrypted file is read with. The bytes are a passphrase to
/// the cipher, which derives the real key from them and the file's salt, so
/// they must be passed raw: not hex-encoded, and not in the `raw:` form.
pub(crate) fn set_key(connection: &Connection, key: &DatabaseKey) -> rusqlite::Result<()> {
    call(sqlite3_key, connection, key)
}

/// Encrypts the whole file in place.
pub(crate) fn change_key(connection: &Connection, key: &DatabaseKey) -> rusqlite::Result<()> {
    call(sqlite3_rekey, connection, key)
}
