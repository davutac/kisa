use std::path::{Path, PathBuf};
use std::{fmt, io};

use kisa_contracts::{SealContext, SealError, Sealer};
use kisa_db::{KeyFileError, database_key_path};
use zeroize::Zeroizing;

use crate::blob::{self, KEY_BYTES};
use crate::key_store::{KeyStore, KeyStoreUnavailable};
use crate::unavailable::credential_storage_message;

/// Seals and opens Kisa's secrets. It holds the sealing key for as long as the app runs, on the
/// heap so that moving the value leaves no copies, and wiped when dropped.
pub struct SecretSealer {
    key: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for SecretSealer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretSealer(redacted)")
    }
}

/// Why the app cannot start with its saved mail. None of these is a reason to make a new key.
#[derive(Debug, thiserror::Error)]
pub enum SealingKeyError {
    /// The store is locked, was refused or failed. Trying again may work.
    #[error("{}", credential_storage_message())]
    Unavailable,
    /// The user did not let this app read the Electron app's key.
    #[error(
        "Kisa needs its key from the Keychain to open your mail. Try again, and allow it when macOS asks."
    )]
    Refused,
    /// There is saved mail, and the key that opens it is gone.
    #[error("The key to Kisa's saved mail is missing from secure credential storage")]
    Missing,
    #[error("The key in secure credential storage is invalid")]
    Invalid,
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl From<KeyStoreUnavailable> for SealingKeyError {
    fn from(_: KeyStoreUnavailable) -> Self {
        Self::Unavailable
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DatabaseKeyError {
    /// There is a database, and the file with the key that opens it is gone.
    #[error("The database's key file is missing")]
    Missing,
    #[error("{0}")]
    File(#[from] KeyFileError),
}

impl SecretSealer {
    /// Gets the sealing key from `store`. On the first start ever, when neither the database at
    /// `database` nor its key file exists, it makes one. Beside either of them a missing key is an
    /// error: a new one would open nothing, and would hide that the old one was lost.
    pub fn unlock(store: &dyn KeyStore, database: &Path) -> Result<Self, SealingKeyError> {
        let key = match store.read()? {
            Some(key) => key,
            None if key_file_exists(database)? || database_exists(database)? => {
                return Err(SealingKeyError::Missing);
            }
            None => create_key(store)?,
        };

        if key.len() == KEY_BYTES {
            Ok(Self { key })
        } else {
            Err(SealingKeyError::Invalid)
        }
    }
}

fn create_key(store: &dyn KeyStore) -> Result<Zeroizing<Vec<u8>>, SealingKeyError> {
    let mut key = Zeroizing::new(vec![0; KEY_BYTES]);
    getrandom::fill(&mut key).map_err(|error| io::Error::other(error.to_string()))?;
    store.write(&key)?;

    // Nothing is sealed yet, so this is the last moment at which a store that only claims to keep
    // the key costs nothing.
    match store.read()? {
        Some(kept) if *kept == *key => Ok(key),
        _ => Err(SealingKeyError::Unavailable),
    }
}

pub(crate) fn key_file_exists(database: &Path) -> io::Result<bool> {
    database_key_path(database).try_exists()
}

/// The write-ahead log can outlive a database file that was moved away, and holds mail too.
pub(crate) fn database_exists(database: &Path) -> io::Result<bool> {
    let mut log = database.as_os_str().to_owned();
    log.push("-wal");

    Ok(database.try_exists()? || PathBuf::from(log).try_exists()?)
}

impl Sealer for SecretSealer {
    fn seal(&self, context: SealContext<'_>, plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
        blob::seal(&self.key, context, plaintext)
    }

    fn open(
        &self,
        context: SealContext<'_>,
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SealError> {
        blob::open(&self.key, context, sealed)
    }
}
