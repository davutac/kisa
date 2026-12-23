//! The lock of Electron's `requestSingleInstanceLock`, which is Chromium's `ProcessSingleton`. An
//! app that finds it taken tells the one that has it, and quits.

#[cfg(unix)]
mod links;
#[cfg(windows)]
mod window;

use std::io;
use std::time::Duration;

#[cfg(unix)]
pub(crate) use links::InstanceLock;
#[cfg(windows)]
pub(crate) use window::InstanceLock;

/// How long an app that has the lock and does not answer yet is taken to be starting, or the last
/// one to be quitting.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(crate) enum LockError {
    /// Another app has the folder open.
    InUse,
    Io(io::Error),
}

impl From<io::Error> for LockError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
