//! The Electron app's sealed secrets, for opening the mailbox both apps share.
//!
//! They are what Chromium's `os_crypt` makes of them, which differs by system: three letters that
//! name the format, then on macOS and Linux AES-128-CBC with a fixed IV under a key derived from a
//! password in the system's store, and on Windows AES-256-GCM under a key that Windows protects.
//! None of them binds a secret to what it belongs to, and CBC authenticates nothing;
//! [`crate::SecretSealer`] does both. These are used only where the other app has to be able to
//! read what is written.

#[cfg_attr(target_os = "macos", path = "electron/keychain.rs")]
#[cfg_attr(windows, path = "electron/local_state.rs")]
#[cfg_attr(not(any(target_os = "macos", windows)), path = "electron/desktop.rs")]
mod store;

use std::path::Path;
use std::sync::Arc;
use std::{fmt, fs};

use aes::Aes128;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use kisa_contracts::{SealContext, SealError, Sealer};
use kisa_db::{DatabaseKey, database_key_path};
use sha1::Sha1;
use zeroize::Zeroizing;

use crate::sealer::SealingKeyError;
use crate::vault::Vault;

const FORMAT_BYTES: usize = 3;
const SALT: &[u8] = b"saltysalt";
const BLOCK_BYTES: usize = 16;
const IV: [u8; BLOCK_BYTES] = [b' '; BLOCK_BYTES];
const NONCE_BYTES: usize = 12;

/// What Electron calls the app: its package's name, and the one that builds with a product name had.
/// A computer may have a key for each.
#[cfg(not(windows))]
const APP_NAMES: [&str; 2] = ["kisa", "Kisa"];

/// How one system's secrets look.
#[derive(Clone, Copy)]
enum Format {
    /// AES-128-CBC, after these letters.
    Password(&'static [u8; FORMAT_BYTES]),
    /// AES-256-GCM, the nonce in front of the text.
    Key,
}

impl Format {
    const fn letters(self) -> &'static [u8; FORMAT_BYTES] {
        match self {
            Self::Password(letters) => letters,
            Self::Key => b"v10",
        }
    }
}

/// Seals and opens secrets as the Electron app does.
pub struct ElectronSealer {
    format: Format,
    key: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for ElectronSealer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ElectronSealer(redacted)")
    }
}

impl ElectronSealer {
    /// `password` is the text of the app's `Safe Storage` item in the Keychain.
    pub fn of_macos(password: &[u8]) -> Self {
        Self::derived(password, 1003, b"v10")
    }

    /// `password` is the text of the app's item in the Secret Service or in `KWallet`.
    pub fn of_linux(password: &[u8]) -> Self {
        Self::derived(password, 1, b"v11")
    }

    /// `key` is what `Local State` holds, opened.
    pub fn of_windows(key: Zeroizing<Vec<u8>>) -> Self {
        Self {
            format: Format::Key,
            key,
        }
    }

    fn derived(password: &[u8], iterations: u32, letters: &'static [u8; FORMAT_BYTES]) -> Self {
        let mut key = Zeroizing::new(vec![0; BLOCK_BYTES]);
        pbkdf2::pbkdf2_hmac::<Sha1>(password, SALT, iterations, &mut key);

        Self {
            format: Format::Password(letters),
            key,
        }
    }

    fn encrypt(&self, plaintext: &[u8]) -> Option<Vec<u8>> {
        match self.format {
            Format::Password(_) => {
                // Room for the padding, so that growing never leaves a copy behind.
                let room = (plaintext.len() / BLOCK_BYTES + 1) * BLOCK_BYTES;
                let mut text = Zeroizing::new(vec![0; room]);
                text[..plaintext.len()].copy_from_slice(plaintext);

                cbc::Encryptor::<Aes128>::new_from_slices(&self.key, &IV)
                    .ok()?
                    .encrypt_padded::<Pkcs7>(&mut text, plaintext.len())
                    .ok()
                    .map(<[u8]>::to_vec)
            }
            Format::Key => {
                let mut nonce = [0; NONCE_BYTES];
                getrandom::fill(&mut nonce).ok()?;
                let sealed = Aes256Gcm::new_from_slice(&self.key)
                    .ok()?
                    .encrypt(&Nonce::from(nonce), plaintext)
                    .ok()?;

                Some([&nonce[..], &sealed].concat())
            }
        }
    }

    fn decrypt(&self, ciphertext: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        match self.format {
            Format::Password(_) => {
                let mut text = Zeroizing::new(ciphertext.to_vec());
                let length = cbc::Decryptor::<Aes128>::new_from_slices(&self.key, &IV)
                    .ok()?
                    .decrypt_padded::<Pkcs7>(&mut text)
                    .ok()?
                    .len();
                text.truncate(length);

                Some(text)
            }
            Format::Key => {
                let (nonce, sealed) = ciphertext.split_first_chunk::<NONCE_BYTES>()?;

                Aes256Gcm::new_from_slice(&self.key)
                    .ok()?
                    .decrypt(&Nonce::from(*nonce), sealed)
                    .ok()
                    .map(Zeroizing::new)
            }
        }
    }

    /// Whether this is the key that sealed the key of `database`.
    fn opens(&self, database: &Path) -> bool {
        // Without authentication another key can seem to open it, one time in 256, so what is
        // inside counts.
        fs::read(database_key_path(database))
            .ok()
            .and_then(|sealed| self.open(SealContext::DatabaseKey, &sealed).ok())
            .is_some_and(|key| DatabaseKey::from_base64(&key).is_ok())
    }
}

impl Sealer for ElectronSealer {
    fn seal(&self, _: SealContext<'_>, plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
        let sealed = self.encrypt(plaintext).ok_or(SealError::Unavailable)?;

        Ok([self.format.letters(), &*sealed].concat())
    }

    fn open(&self, _: SealContext<'_>, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealError> {
        sealed
            .strip_prefix(self.format.letters())
            .and_then(|ciphertext| self.decrypt(ciphertext))
            .ok_or(SealError::Unreadable)
    }
}

/// Where the Electron app keeps the key to its secrets. It is only ever read: making a new one, as
/// Electron does when there is none, would hide that the key to the user's mail is gone.
#[derive(Clone, Copy, Debug)]
pub struct ElectronVault;

impl Vault for ElectronVault {
    fn unlock(&self, database: &Path) -> Result<Arc<dyn Sealer>, SealingKeyError> {
        Ok(Arc::new(choose(database, store::sealers(database))?))
    }
}

/// The one of `sealers` that opens the key of `database`. With none that does, the first one found,
/// whose failure to open it is then what the user is told. What keeps a store from being looked
/// into counts only when no other one has the key.
fn choose(
    database: &Path,
    sealers: impl IntoIterator<Item = Result<Option<ElectronSealer>, SealingKeyError>>,
) -> Result<ElectronSealer, SealingKeyError> {
    let mut first = None;
    let mut failure = None;

    for sealer in sealers {
        match sealer {
            Ok(Some(sealer)) if sealer.opens(database) => return Ok(sealer),
            Ok(Some(sealer)) => {
                first.get_or_insert(sealer);
            }
            Ok(None) => {}
            // Whoever just said no is not asked again.
            Err(SealingKeyError::Refused) => return Err(SealingKeyError::Refused),
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }

    match (failure, first) {
        (Some(failure), _) => Err(failure),
        (None, first) => first.ok_or(SealingKeyError::Missing),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn database_of(sealer: &ElectronSealer) -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("mail.sqlite");
        let key = DatabaseKey::generate().unwrap();
        let sealed = sealer
            .seal(SealContext::DatabaseKey, key.to_base64().as_bytes())
            .unwrap();
        fs::write(database_key_path(&database), sealed).unwrap();

        (directory, database)
    }

    fn found(password: &[u8]) -> Result<Option<ElectronSealer>, SealingKeyError> {
        Ok(Some(ElectronSealer::of_macos(password)))
    }

    #[test]
    fn of_two_keys_the_one_that_opens_the_mailbox_is_used() {
        for password in [&b"one"[..], b"two"] {
            let (_directory, database) = database_of(&ElectronSealer::of_macos(password));

            let sealer = choose(&database, [found(b"one"), found(b"two")]).unwrap();
            assert_eq!(*sealer.key, *ElectronSealer::of_macos(password).key);

            // A store that is not there does not matter then.
            let unavailable = Err(SealingKeyError::Unavailable);
            choose(&database, [unavailable, found(password)]).unwrap();
        }
    }

    #[test]
    fn a_refused_or_missing_key_is_told_apart_from_a_wrong_one() {
        let (_directory, database) = database_of(&ElectronSealer::of_macos(b"three"));

        let refused = choose(&database, [found(b"one"), Err(SealingKeyError::Refused)]);
        assert!(matches!(refused, Err(SealingKeyError::Refused)));
        let missing = choose(&database, [Ok(None), Ok(None)]);
        assert!(matches!(missing, Err(SealingKeyError::Missing)));
        let wrong = choose(&database, [found(b"one"), found(b"two")]).unwrap();
        assert!(crate::database_key(&wrong, &database).is_err());
    }

    #[test]
    fn each_systems_secrets_open_with_their_own_key_only() {
        let key = |byte| ElectronSealer::of_windows(Zeroizing::new(vec![byte; 32]));
        let sealers = [
            ElectronSealer::of_macos(b"one"),
            ElectronSealer::of_linux(b"one"),
            key(1),
        ];

        for sealer in &sealers {
            let sealed = sealer.seal(SealContext::DatabaseKey, b"text").unwrap();
            let opened = sealer.open(SealContext::DatabaseKey, &sealed).unwrap();
            assert_eq!(*opened, b"text");
        }

        let sealed = key(1).seal(SealContext::DatabaseKey, b"text").unwrap();
        assert_ne!(
            sealed,
            key(1).seal(SealContext::DatabaseKey, b"text").unwrap()
        );
        assert!(key(2).open(SealContext::DatabaseKey, &sealed).is_err());
        assert!(key(1).open(SealContext::DatabaseKey, &sealed[..9]).is_err());
    }
}
