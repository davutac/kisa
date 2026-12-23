//! Sharing one mailbox with the Electron app.
//!
//! Both apps can open the same folder, but never at once: each would sync the accounts and send the
//! scheduled mail by itself. [`SharedMailbox::open`] takes the lock that keeps two copies of the
//! Electron app apart, so whichever of the two starts first keeps the other out.

mod backup;
mod leveldb;
mod lock;
mod preferences;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kisa_db::{database_key_path, database_path};

use lock::{InstanceLock, LockError};
pub use preferences::{local_storage, take_window_places};

/// The Electron app's folder, beside this app's own.
const FOLDER: &str = "kisa";
/// In this app's own folder.
const BACKUP: &str = "kisa-before-sharing";

type OnOtherLaunch = dyn Fn() + Send + Sync;

pub struct SharedMailbox {
    folder: PathBuf,
    backup: PathBuf,
    lock: Mutex<Option<InstanceLock>>,
    on_other_launch: std::sync::Arc<OnOtherLaunch>,
}

/// Why the mailbox stays closed. The words are for the user.
#[derive(Debug, thiserror::Error)]
pub enum SharedMailboxError {
    #[error("Your mail is open in the other Kisa app. Quit that app completely, then try again.")]
    InUse,
    #[error("Kisa could not make sure that no other app has your mail open.")]
    Lock(#[source] io::Error),
    #[error("Kisa could not save a copy of your mailbox first, so it was left as it is.")]
    Backup(#[source] io::Error),
}

impl SharedMailbox {
    /// The Electron app's mailbox under `data_folder`, if there is one with its key. Only whether
    /// the files exist is looked at. `own_folder` is this app's.
    ///
    /// `on_other_launch` is called, on another thread, when the user starts the Electron app while
    /// this one has the mailbox: that app quits, and this one should come forward in its place.
    pub fn find(
        data_folder: &Path,
        own_folder: &Path,
        on_other_launch: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let folder = data_folder.join(FOLDER);
        let database = database_path(&folder, false);

        (database.is_file() && database_key_path(&database).is_file()).then(|| Self {
            folder,
            backup: own_folder.join(BACKUP),
            lock: Mutex::default(),
            on_other_launch: std::sync::Arc::new(on_other_launch),
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps the Electron app out, and the first time ever puts a copy of the mailbox aside. Call
    /// it before anything in the folder is read for good, and again after a failed start: what it
    /// has it keeps. Blocks.
    pub fn open(&self) -> Result<(), SharedMailboxError> {
        let mut held = self.held();

        if held.as_ref().is_none_or(|lock| !lock.is_held()) {
            // The one that was lost goes first, or it would take the new one's socket for its own.
            *held = None;
            let on_other_launch = std::sync::Arc::clone(&self.on_other_launch);
            let lock = InstanceLock::take(&self.folder, move || on_other_launch());
            *held = Some(lock.map_err(|error| match error {
                LockError::InUse => SharedMailboxError::InUse,
                LockError::Io(error) => SharedMailboxError::Lock(error),
            })?);
        }

        backup::make_once(&database_path(&self.folder, false), &self.backup)
            .map_err(SharedMailboxError::Backup)
    }

    /// Lets the Electron app in again. Only once the database is closed and nothing is written to
    /// the folder any more.
    pub fn close(&self) {
        *self.held() = None;
    }

    fn held(&self) -> MutexGuard<'_, Option<InstanceLock>> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
