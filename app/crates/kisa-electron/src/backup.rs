//! A copy of the mailbox as it was before this app first opened it.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use kisa_files::create_private_dir;

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = OsString::from(path);
    path.push(suffix);
    path.into()
}

/// Copies `database`, its log and its key into `folder`, unless that is there. It stays encrypted.
/// Nothing may write to the database meanwhile. On APFS the copy takes no time and no space until
/// either side changes.
pub(crate) fn make_once(database: &Path, folder: &Path) -> io::Result<()> {
    if folder.try_exists()? {
        return Ok(());
    }

    // Under another name until it is whole, so that a half one never passes for a backup.
    let unfinished = with_suffix(folder, ".unfinished");
    match fs::remove_dir_all(&unfinished) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    create_private_dir(&unfinished)?;

    for suffix in ["", ".key", "-wal"] {
        let source = with_suffix(database, suffix);
        if suffix == "-wal" && !source.try_exists()? {
            continue;
        }

        let name = source.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let copy = unfinished.join(name);
        fs::copy(&source, &copy)?;
        // Windows writes a file out only through a handle that may write.
        File::options().write(true).open(&copy)?.sync_all()?;
    }

    fs::rename(&unfinished, folder)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_mailbox_as_it_was_the_first_time() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("mail.sqlite");
        let write = |suffix: &str, text: &str| fs::write(with_suffix(&database, suffix), text);
        let folder = directory.path().join("own/backup");
        for suffix in ["", ".key", "-wal"] {
            write(suffix, "before").unwrap();
        }
        // Left by a start that was cut off.
        fs::create_dir_all(with_suffix(&folder, ".unfinished")).unwrap();

        make_once(&database, &folder).unwrap();
        write("", "after").unwrap();
        make_once(&database, &folder).unwrap();

        for name in ["mail.sqlite", "mail.sqlite.key", "mail.sqlite-wal"] {
            assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), "before");
        }
        assert!(!with_suffix(&folder, ".unfinished").exists());
    }

    #[test]
    fn a_copy_that_fails_does_not_pass_for_one() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("mail.sqlite");
        fs::write(&database, "before").unwrap();
        let folder = directory.path().join("backup");

        assert!(make_once(&database, &folder).is_err());

        assert!(!folder.exists());
    }
}
