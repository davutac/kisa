//! Where the sealing key is kept.

use std::fmt;
use std::sync::{Mutex, PoisonError};

use rune_shell::credentials::Credentials;
use zeroize::Zeroizing;

/// Names the key's version, so that a later kind of key can live beside this one.
const SEALING_KEY_ACCOUNT: &str = "sealing-key-v1";

/// A place for one secret. Everything Kisa asks of a credential store, so that another adapter can
/// take the place of the system one.
///
/// `Ok(None)` is a promise that the store was read and holds no key. Anything short of that, such
/// as a locked store or a refused prompt, is an error: taking it for a missing key could end with
/// a new key over saved mail that only the old one opens.
pub trait KeyStore: Send + Sync {
    fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, KeyStoreUnavailable>;
    fn write(&self, key: &[u8]) -> Result<(), KeyStoreUnavailable>;
}

/// The store is locked, was refused by the user, or failed. Trying again may work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the credential store is unavailable")]
pub struct KeyStoreUnavailable;

/// The system's credential store: the Keychain on macOS, Credential Manager on Windows, the
/// Secret Service on Linux.
#[derive(Clone, Debug)]
pub struct SystemKeyStore {
    service: String,
}

impl SystemKeyStore {
    /// `service` is the app's bundle id. A development build needs one of its own, or it would
    /// share the installed app's key.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// Rune hands out a store in memory when it runs headless or `RUNE_CREDENTIALS=memory` is set.
    /// A key kept there is gone at quit, with everything sealed by it, so that one is refused.
    fn credentials() -> Result<Credentials, KeyStoreUnavailable> {
        let credentials = Credentials::system();

        if credentials.is_persistent() {
            Ok(credentials)
        } else {
            Err(KeyStoreUnavailable)
        }
    }
}

// Rune's errors are dropped rather than passed on: their text is a system status, and every one of
// them means the same here.
impl KeyStore for SystemKeyStore {
    fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, KeyStoreUnavailable> {
        let found = Self::credentials()?
            .read_account(&self.service, SEALING_KEY_ACCOUNT)
            .map_err(|_| KeyStoreUnavailable)?;

        Ok(found.map(|found| Zeroizing::new(found.secret().to_vec())))
    }

    fn write(&self, key: &[u8]) -> Result<(), KeyStoreUnavailable> {
        Self::credentials()?
            .write_account(&self.service, SEALING_KEY_ACCOUNT, key)
            .map_err(|_| KeyStoreUnavailable)
    }
}

/// Forgets its key with the process: for tests and for demo mode, whose mailbox is as short-lived.
#[derive(Default)]
pub struct MemoryKeyStore(Mutex<Option<Zeroizing<Vec<u8>>>>);

impl fmt::Debug for MemoryKeyStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MemoryKeyStore(redacted)")
    }
}

impl KeyStore for MemoryKeyStore {
    fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, KeyStoreUnavailable> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }

    fn write(&self, key: &[u8]) -> Result<(), KeyStoreUnavailable> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Zeroizing::new(key.to_vec()));

        Ok(())
    }
}
