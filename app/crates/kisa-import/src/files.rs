//! Every change this crate makes to a file, one small step at a time.
//!
//! The order of these steps is what makes an import safe, so they all go through one place, where
//! a test can stop the work at any of them.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use uuid::Uuid;

/// Only the user may read a mail database, its key or its backup.
const PRIVATE_FILE: u32 = 0o600;
const PRIVATE_FOLDER: u32 = 0o700;

#[derive(Clone, Copy)]
pub(crate) enum Step<'a> {
    /// With the folders above it. One that exists is left as it is.
    CreateFolder(&'a Path),
    /// Over whatever is there.
    Copy {
        from: &'a Path,
        to: &'a Path,
    },
    /// A new file.
    Write {
        to: &'a Path,
        contents: &'a [u8],
    },
    /// Takes every right to a file or folder from everyone but its owner.
    Restrict {
        path: &'a Path,
        mode: u32,
    },
    /// A file's contents are safe from a power cut only after this.
    Sync(&'a Path),
    /// Names live in the folder: a file created, renamed or removed in it is safely so only after
    /// this.
    SyncFolder(&'a Path),
    Rename {
        from: &'a Path,
        to: &'a Path,
    },
    /// A file, if it is there.
    Remove(&'a Path),
    RemoveEmptyFolder(&'a Path),
    /// A folder with all it holds, if it is there.
    RemoveFolder(&'a Path),
}

impl Step<'_> {
    pub(crate) fn perform(self) -> io::Result<()> {
        match self {
            Self::CreateFolder(path) => {
                let mut folder = fs::DirBuilder::new();
                folder.recursive(true);
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut folder, PRIVATE_FOLDER);
                folder.create(path)
            }
            Self::Copy { from, to } => fs::copy(from, to).map(drop),
            Self::Write { to, contents } => {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, PRIVATE_FILE);
                options.open(to)?.write_all(contents)
            }
            #[cfg(unix)]
            Self::Restrict { path, mode } => {
                fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))
            }
            // Windows keeps a user's folders to that user by itself.
            #[cfg(not(unix))]
            Self::Restrict { path, mode } => {
                let _ = (path, mode);
                Ok(())
            }
            Self::Sync(path) => sync(&OpenOptions::new().read(true).write(true).open(path)?),
            #[cfg(unix)]
            Self::SyncFolder(path) => sync(&File::open(path)?),
            // There a folder cannot be waited for; NTFS keeps names safe in its journal.
            #[cfg(not(unix))]
            Self::SyncFolder(path) => {
                let _ = path;
                Ok(())
            }
            Self::Rename { from, to } => fs::rename(from, to),
            Self::Remove(path) => unless_missing(fs::remove_file(path)),
            Self::RemoveEmptyFolder(path) => fs::remove_dir(path),
            Self::RemoveFolder(path) => unless_missing(fs::remove_dir_all(path)),
        }
    }
}

/// Waits until the disk itself has the file. Some network and removable drives have no way to do
/// that; there a finished write is all that can be had.
pub(crate) fn sync(file: &File) -> io::Result<()> {
    const ENOTTY: i32 = 25;

    match file.sync_all() {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
            ) || (cfg!(unix) && error.raw_os_error() == Some(ENOTTY)) =>
        {
            Ok(())
        }
        result => result,
    }
}

fn unless_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The disk. In a test it can be one that stops, or one that remembers what it was told.
#[derive(Clone, Default)]
pub(crate) struct Files {
    #[cfg(test)]
    pub(crate) probe: Option<std::sync::Arc<crate::tests::probe::Probe>>,
}

impl Files {
    fn run(&self, step: Step<'_>) -> io::Result<()> {
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            return probe.run(step);
        }

        step.perform()
    }

    pub(crate) fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.run(Step::CreateFolder(path))
    }

    pub(crate) fn restrict_folder(&self, path: &Path) -> io::Result<()> {
        let mode = PRIVATE_FOLDER;
        self.run(Step::Restrict { path, mode })
    }

    /// The copy can be cut short, and is not synced.
    pub(crate) fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.run(Step::Copy { from, to })?;
        let mode = PRIVATE_FILE;
        self.run(Step::Restrict { path: to, mode })
    }

    pub(crate) fn copy_if_present(&self, from: &Path, to: &Path) -> io::Result<()> {
        unless_missing(self.copy(from, to))
    }

    pub(crate) fn sync(&self, path: &Path) -> io::Result<()> {
        self.run(Step::Sync(path))
    }

    pub(crate) fn sync_folder(&self, path: &Path) -> io::Result<()> {
        self.run(Step::SyncFolder(path))
    }

    pub(crate) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.run(Step::Rename { from, to })
    }

    pub(crate) fn remove(&self, path: &Path) -> io::Result<()> {
        self.run(Step::Remove(path))
    }

    pub(crate) fn remove_empty_folder(&self, path: &Path) -> io::Result<()> {
        self.run(Step::RemoveEmptyFolder(path))
    }

    pub(crate) fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.run(Step::RemoveFolder(path))
    }

    /// Puts `contents` at `path` in one step, so that a reader finds the old file or the new one,
    /// whole, even after a power cut.
    pub(crate) fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        let temporary = with_suffix(path, &format!(".{}.tmp", Uuid::new_v4()));
        let to = temporary.as_path();
        let written = self
            .run(Step::Write { to, contents })
            .and_then(|()| self.sync(to))
            .and_then(|()| self.rename(to, path));

        if written.is_err() {
            let _ = self.remove(to);
        }

        written?;
        self.sync_folder(folder_of(path))
    }
}

/// Appends to the whole file name.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

pub(crate) fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new("."))
}
