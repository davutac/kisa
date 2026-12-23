use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::paths::with_suffix;

const KEY_BYTES: usize = 32;
const ENCODED_KEY_BYTES: usize = KEY_BYTES.div_ceil(3) * 4;

/// The 32 bytes that open the database. On the heap so that moving the value
/// leaves no copies behind, wiped when dropped, and never printed.
#[derive(Clone)]
pub struct DatabaseKey(Zeroizing<Vec<u8>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidDatabaseKey {
    #[error("Database encryption key must be 32 bytes")]
    Length,
    #[error("Database key is invalid")]
    Encoding,
}

impl DatabaseKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, InvalidDatabaseKey> {
        if bytes.len() == KEY_BYTES {
            Ok(Self(Zeroizing::new(bytes.to_vec())))
        } else {
            Err(InvalidDatabaseKey::Length)
        }
    }

    pub fn generate() -> io::Result<Self> {
        let mut bytes = Zeroizing::new(vec![0; KEY_BYTES]);
        getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;

        Ok(Self(bytes))
    }

    /// Reads the one canonical base64 form [`Self::to_base64`] writes.
    pub fn from_base64(encoded: &[u8]) -> Result<Self, InvalidDatabaseKey> {
        if encoded.len() != ENCODED_KEY_BYTES {
            return Err(InvalidDatabaseKey::Encoding);
        }

        let mut bytes = Zeroizing::new(vec![0; base64::decoded_len_estimate(encoded.len())]);
        let length = STANDARD
            .decode_slice(encoded, &mut bytes)
            .map_err(|_| InvalidDatabaseKey::Encoding)?;

        Self::from_bytes(&bytes[..length]).map_err(|_| InvalidDatabaseKey::Encoding)
    }

    pub fn to_base64(&self) -> Zeroizing<String> {
        // Reserved in full, so growing never leaves a partial copy behind.
        let mut encoded = Zeroizing::new(String::with_capacity(ENCODED_KEY_BYTES));
        STANDARD.encode_string(self.as_bytes(), &mut encoded);

        encoded
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for DatabaseKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DatabaseKey(redacted)")
    }
}

pub type SealerError = Box<dyn std::error::Error + Send + Sync>;

/// Seals small secrets with something only this user on this computer has. The
/// real one belongs to `kisa-secrets`; its errors must not carry what it was
/// given. Both calls may block on the system's credential store.
pub trait KeySealer: Send + Sync {
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, SealerError>;
    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealerError>;
}

#[derive(Debug, thiserror::Error)]
pub enum KeyFileError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Sealer(SealerError),
    #[error("{0}")]
    Invalid(#[from] InvalidDatabaseKey),
}

/// Removes the temporary file however the write ends. After the rename it no
/// longer exists, which is the outcome wanted.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Written beside the target, synced, then renamed over it, so the key file is
/// always either the old whole one or the new whole one.
fn write_key_file(path: &Path, sealed: &[u8]) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;

    let temporary = with_suffix(path, &format!(".{}.tmp", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);

    let mut file = options.open(&temporary)?;
    let _cleanup = RemoveOnDrop(temporary.clone());
    file.write_all(sealed)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;

    // The rename itself lives in the directory. A key lost to a power cut
    // would take the whole database with it. Not every file system can do this.
    if let Ok(directory) = File::open(directory) {
        let _ = directory.sync_all();
    }

    Ok(())
}

/// Seals `key` into the file at `path`, replacing the one there in one step.
pub fn seal_database_key(
    path: &Path,
    key: &DatabaseKey,
    sealer: &dyn KeySealer,
) -> Result<(), KeyFileError> {
    let sealed = sealer
        .seal(key.to_base64().as_bytes())
        .map_err(KeyFileError::Sealer)?;

    Ok(write_key_file(path, &sealed)?)
}

/// The key in the file at `path`, or a new one saved there when there is no
/// file. A file that cannot be read or opened is an error and is left alone:
/// replacing it would make the database it opens unreadable for good.
pub fn load_or_create_database_key(
    path: &Path,
    sealer: &dyn KeySealer,
) -> Result<DatabaseKey, KeyFileError> {
    match fs::read(path) {
        Ok(sealed) => {
            let encoded = sealer.open(&sealed).map_err(KeyFileError::Sealer)?;

            Ok(DatabaseKey::from_base64(&encoded)?)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let key = DatabaseKey::generate()?;
            seal_database_key(path, &key, sealer)?;

            Ok(key)
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Prefix;

    impl KeySealer for Prefix {
        fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, SealerError> {
            Ok([b"sealed:", plaintext].concat())
        }

        fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealerError> {
            let plaintext = sealed.strip_prefix(b"sealed:").ok_or("not sealed")?;

            Ok(Zeroizing::new(plaintext.to_vec()))
        }
    }

    /// Stands in for a credential store that lost, refused or garbled the key.
    struct Broken(Option<&'static [u8]>);

    impl KeySealer for Broken {
        fn seal(&self, _: &[u8]) -> Result<Vec<u8>, SealerError> {
            Err("locked".into())
        }

        fn open(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealerError> {
            self.0
                .map(|bytes| Zeroizing::new(bytes.to_vec()))
                .ok_or_else(|| "locked".into())
        }
    }

    fn files_in(directory: &Path) -> Vec<String> {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn creates_and_reopens_the_same_256_bit_key() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("database/app.sqlite.key");

        let created = load_or_create_database_key(&path, &Prefix).unwrap();
        let reopened = load_or_create_database_key(&path, &Prefix).unwrap();

        assert_eq!(created.as_bytes().len(), 32);
        assert_ne!(created.as_bytes(), [0; 32]);
        assert_eq!(reopened.as_bytes(), created.as_bytes());
        assert_eq!(files_in(path.parent().unwrap()), ["app.sqlite.key"]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn does_not_replace_an_unreadable_saved_key() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("app.sqlite.key");
        let created = load_or_create_database_key(&path, &Prefix).unwrap();

        // Too short, not base64, and base64 with stray bits after the key.
        let stray_bits = b"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB=".as_slice();
        for answer in [b"invalid".as_slice(), &[b'!'; 44], stray_bits] {
            let error = load_or_create_database_key(&path, &Broken(Some(answer))).unwrap_err();
            assert_eq!(error.to_string(), "Database key is invalid");
        }

        let error = load_or_create_database_key(&path, &Broken(None)).unwrap_err();
        assert!(matches!(error, KeyFileError::Sealer(_)));

        let reopened = load_or_create_database_key(&path, &Prefix).unwrap();
        assert_eq!(reopened.as_bytes(), created.as_bytes());
    }

    #[test]
    fn a_failed_seal_keeps_the_saved_key() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("app.sqlite.key");
        let created = load_or_create_database_key(&path, &Prefix).unwrap();
        let other = DatabaseKey::generate().unwrap();

        assert!(seal_database_key(&path, &other, &Broken(None)).is_err());

        let reopened = load_or_create_database_key(&path, &Prefix).unwrap();
        assert_eq!(reopened.as_bytes(), created.as_bytes());
        assert_eq!(files_in(directory.path()), ["app.sqlite.key"]);
    }

    #[test]
    fn a_key_is_never_printed() {
        let key = DatabaseKey::from_bytes(&[0xAB; 32]).unwrap();

        assert_eq!(format!("{key:?}"), "DatabaseKey(redacted)");
    }
}
