//! The lock on Windows.
//!
//! A hidden window with the folder's path for a title is what a second app looks for, and it answers
//! that app. Beside it `lockfile` in the folder is kept open, which also keeps out an app of another
//! session of the same user, who cannot see the window. Windows deletes that file when its app ends,
//! however it ends. A mutex keeps two apps that start at once from both finding nothing.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use kisa_windows::{LaunchWindow, NamedMutex};

use super::{LockError, PATIENCE};

const LOCK_FILE: &str = "lockfile";
const BETWEEN_LOOKS: Duration = Duration::from_millis(100);
/// Electron names it after the app.
const STARTUP_MUTEX: &str = r"Local\kisaProcessSingletonStartup";

const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const ERROR_SHARING_VIOLATION: i32 = 32;

pub(crate) struct InstanceLock {
    // Fields are dropped in this order. The window goes first, as Chromium's does.
    window: LaunchWindow,
    _file: File,
}

impl InstanceLock {
    /// Takes the folder's lock, or finds out that a running app has it. `on_launch` is called on
    /// another thread for each app that was turned away.
    pub fn take(folder: &Path, on_launch: impl Fn() + Send + 'static) -> Result<Self, LockError> {
        // Whoever holds it is about to have the lock.
        let _starting = NamedMutex::take(STARTUP_MUTEX, PATIENCE)?.ok_or(LockError::InUse)?;

        if LaunchWindow::is_open(folder) {
            return Err(LockError::InUse);
        }

        let file = open_lock_file(&folder.join(LOCK_FILE))?;
        let window = LaunchWindow::open(folder, on_launch)?;

        Ok(Self {
            window,
            _file: file,
        })
    }

    /// Whether the lock is still this one's. Nothing can take it over while this app runs.
    pub fn is_held(&self) -> bool {
        self.window.is_answering()
    }
}

fn open_lock_file(path: &Path) -> Result<File, LockError> {
    let give_up = Instant::now() + PATIENCE;

    loop {
        let opened = OpenOptions::new()
            .access_mode(GENERIC_WRITE)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(path);

        match opened {
            Ok(file) => return Ok(file),
            Err(error) if !is_in_use(&error) => return Err(error.into()),
            Err(_) if Instant::now() >= give_up => return Err(LockError::InUse),
            Err(_) => thread::sleep(BETWEEN_LOOKS),
        }
    }
}

fn is_in_use(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_second_app_is_turned_away_until_the_first_lets_go() {
        let folder = tempfile::tempdir().unwrap();
        let first = InstanceLock::take(folder.path(), || {}).unwrap();

        assert!(first.is_held());
        assert!(LaunchWindow::is_open(folder.path()));
        let second = InstanceLock::take(folder.path(), || {});
        assert!(matches!(second, Err(LockError::InUse)));

        drop(first);
        assert!(!LaunchWindow::is_open(folder.path()));
        assert!(!folder.path().join(LOCK_FILE).exists());
        InstanceLock::take(folder.path(), || {}).unwrap();
    }
}
