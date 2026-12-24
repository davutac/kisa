//! The `.kisa-key` file: the database's key as the user can carry it to another computer.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use kisa_contracts::{
    ConfirmDialog, FileFilter, Reply, SaveFileDialog, SaveOutcome, ShellPort, fallback,
};
use kisa_db::DatabaseKey;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::dialogs::ask;
use crate::files::sync;

const FORMAT: &str = "kisa-database-recovery-key";
const VERSION: u32 = 1;
pub(crate) const EXTENSION: &str = "kisa-key";

/// More than any file this app or the Electron one writes, so that its text is read into one
/// buffer that never grows and leaves copies behind.
const MAX_FILE_BYTES: usize = 4096;
const WRITTEN_BYTES: usize = 256;

/// Borrows the key's text, so that the only copy is in the wiped buffer around it.
#[derive(Serialize, Deserialize)]
struct RecoveryKeyFile<'a> {
    format: &'a str,
    key: &'a str,
    version: u32,
}

/// Quotes nothing of the file.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Database recovery key is invalid")]
pub(crate) struct InvalidRecoveryKey;

pub(crate) fn encode(key: &DatabaseKey) -> Result<Zeroizing<Vec<u8>>, InvalidRecoveryKey> {
    let key = key.to_base64();
    let mut contents = Zeroizing::new(Vec::with_capacity(WRITTEN_BYTES));
    let file = RecoveryKeyFile {
        format: FORMAT,
        key: &key,
        version: VERSION,
    };
    serde_json::to_writer_pretty(&mut *contents, &file).map_err(|_| InvalidRecoveryKey)?;
    contents.push(b'\n');

    Ok(contents)
}

pub(crate) fn decode(contents: &[u8]) -> Result<DatabaseKey, InvalidRecoveryKey> {
    let file: RecoveryKeyFile<'_> =
        serde_json::from_slice(contents).map_err(|_| InvalidRecoveryKey)?;

    if file.format != FORMAT || file.version != VERSION {
        return Err(InvalidRecoveryKey);
    }

    DatabaseKey::from_base64(file.key.as_bytes()).map_err(|_| InvalidRecoveryKey)
}

pub(crate) fn read(path: &Path) -> io::Result<DatabaseKey> {
    let mut contents = Zeroizing::new(vec![0; MAX_FILE_BYTES]);
    let mut file = File::open(path)?;
    let mut length = 0;

    while length < contents.len() {
        match file.read(&mut contents[length..]) {
            Ok(0) => break,
            Ok(read) => length += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }

    // A longer file is cut off here, and then does not decode.
    decode(&contents[..length]).map_err(io::Error::other)
}

fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    // A file being replaced keeps its old rights, so they are narrowed before the key is in it.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(contents)?;

    sync(&file)
}

pub(crate) fn file_filter() -> FileFilter {
    FileFilter {
        name: "Kisa recovery key".into(),
        extensions: vec![EXTENSION.into()],
    }
}

/// Warns, asks where, and saves `key` there. The key is wiped when this ends.
pub async fn export_recovery_key(
    shell: &dyn ShellPort,
    key: DatabaseKey,
    is_development: bool,
) -> Reply<SaveOutcome> {
    let failed = fallback::EXPORT_DATABASE_RECOVERY_KEY;
    let warning = ConfirmDialog {
        title: "Export database recovery key?".into(),
        message: "Anyone with this recovery key can read your local mail database.".into(),
        detail: "Store it somewhere secure. Kisa will never ask you to share it.".into(),
        accept: "Export Key".into(),
        refuse: "Cancel".into(),
        accept_is_default: false,
        warning: true,
    };

    if !ask(|done| shell.confirm(warning, done))
        .await
        .map_err(|_| failed)?
    {
        return Ok(SaveOutcome::Cancelled);
    }

    let destination = SaveFileDialog {
        title: "Export database recovery key".into(),
        default_name: if is_development {
            "Kisa Development Database Recovery Key.kisa-key"
        } else {
            "Kisa Database Recovery Key.kisa-key"
        }
        .into(),
        filters: vec![file_filter()],
        parent: None,
    };
    let path = ask(|done| shell.choose_save_path(destination, done))
        .await
        .map_err(|_| failed)?;

    let Some(path) = path.filter(|path| !path.as_os_str().is_empty()) else {
        return Ok(SaveOutcome::Cancelled);
    };

    let saved = tokio::task::spawn_blocking(move || {
        let contents = encode(&key).map_err(io::Error::other)?;
        write(&path, &contents)
    })
    .await;

    match saved {
        Ok(Ok(())) => Ok(SaveOutcome::Saved),
        Ok(Err(error)) => {
            tracing::warn!(%error, "could not write a recovery key");
            Err(failed.into())
        }
        Err(_) => Err(failed.into()),
    }
}
