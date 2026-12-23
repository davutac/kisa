//! What differs between systems about the user's files.
//!
//! On Windows the folders Kisa keeps its data in are the user's alone by their access lists, which
//! new files inherit. Elsewhere each file says so itself, by its mode.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
const DIRECTORY_MODE: u32 = 0o700;
#[cfg(unix)]
const FILE_MODE: u32 = 0o600;

/// The whole path, with links followed. On Windows it is spelled as users and the Electron app
/// spell it, `C:\..` and not `\\?\C:\..`: stored paths are compared with it.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    dunce::canonicalize(path)
}

/// Makes a folder, and those above it, that only the user can open. One that is there already is
/// made private too.
pub fn create_private_dir(directory: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, DIRECTORY_MODE);
    builder.create(directory)?;
    #[cfg(unix)]
    fs::set_permissions(
        directory,
        std::os::unix::fs::PermissionsExt::from_mode(DIRECTORY_MODE),
    )?;
    #[cfg(not(unix))]
    fs::metadata(directory)?;

    Ok(())
}

/// Options for writing a file that only the user can read, if they make a new one.
pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, FILE_MODE);

    options
}

/// Opens a file to read it. Where the system can, it neither follows a link put in the file's
/// place nor waits for the other end of a pipe. On Windows [`FileId`] alone shows a file put there.
pub fn open_in_place(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );

    options.open(path)
}

/// Whether two paths lead to one file: spelled differently, through a link, or as a second name of it.
///
/// Neither is opened where that can be helped. One of them may be the open database, and on Unix
/// closing any other handle to that lets go of `SQLite`'s locks on it.
pub fn is_same_file(one: &Path, other: &Path) -> io::Result<bool> {
    Ok(numbers_at(one)? == numbers_at(other)?)
}

#[cfg(unix)]
fn numbers_at(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path)?;

    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn numbers_at(path: &Path) -> io::Result<(u64, u64)> {
    numbers(&File::open(path)?)
}

/// Which file on which volume, whatever its name.
///
/// The Electron app kept both as JavaScript numbers, which round what is above 2^53, as the ids on
/// Windows often are. They are rounded the same way here, so that what either app stored is equal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileId {
    pub device: String,
    pub inode: String,
}

impl FileId {
    pub fn of(file: &File) -> io::Result<Self> {
        let (device, inode) = numbers(file)?;

        Ok(Self {
            device: as_javascript(device),
            inode: as_javascript(inode),
        })
    }
}

#[cfg(unix)]
fn numbers(file: &File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;

    let metadata = file.metadata()?;

    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn numbers(file: &File) -> io::Result<(u64, u64)> {
    let found = winapi_util::file::information(file)?;

    Ok((found.volume_serial_number(), found.file_index()))
}

#[allow(
    clippy::cast_precision_loss,
    reason = "losing it as JavaScript does is the point"
)]
fn as_javascript(number: u64) -> String {
    (number as f64).to_string()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The expected texts are what `String(Number(..))` gives.
    #[test]
    fn ids_are_written_as_the_electron_app_wrote_them() {
        assert_eq!(as_javascript(16_777_234), "16777234");
        assert_eq!(as_javascript(9_007_199_254_740_993), "9007199254740992");
        assert_eq!(as_javascript(u64::MAX), "18446744073709552000");
    }

    #[test]
    fn a_file_put_in_anothers_place_has_another_id() {
        let folder = tempfile::tempdir().unwrap();
        let [path, other] = ["a", "b"].map(|name| folder.path().join(name));
        fs::write(&path, "one").unwrap();
        fs::write(&other, "one").unwrap();
        let first = open_in_place(&path).unwrap();
        let id = FileId::of(&first).unwrap();

        assert_eq!(FileId::of(&open_in_place(&path).unwrap()).unwrap(), id);
        fs::rename(&other, &path).unwrap();
        assert_ne!(FileId::of(&open_in_place(&path).unwrap()).unwrap(), id);
    }

    #[test]
    fn a_whole_path_is_spelled_as_users_spell_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = canonicalize(folder.path()).unwrap();

        assert!(path.is_absolute());
        assert!(!path.to_str().unwrap().starts_with(r"\\?\"));
    }
}
