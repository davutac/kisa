//! The copy an import works on, beside the current database under a name of its own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use kisa_contracts::Sealer;
use kisa_db::{DatabaseKey, seal_database_key};
use kisa_secrets::KeyFileSealer;
use tokio_util::sync::CancellationToken;

use crate::files::{Files, folder_of, with_suffix};
use crate::manifest::{Manifest, Progress, staged_prefix};

/// How often a database that changes while it is copied is copied again.
const COPY_ATTEMPTS: usize = 3;
/// Longer than a system's clock for files stands still, which is 10 ms on Linux and 16 on Windows.
const CLOCK_TICK: Duration = Duration::from_millis(50);

pub(crate) fn log_of(database: &Path) -> PathBuf {
    with_suffix(database, "-wal")
}

pub(crate) fn shared_memory_of(database: &Path) -> PathBuf {
    with_suffix(database, "-shm")
}

pub(crate) fn remove_database(files: &Files, database: &Path) -> io::Result<()> {
    files.remove(database)?;
    files.remove(&shared_memory_of(database))?;
    files.remove(&log_of(database))
}

/// What tells whether a file was written since. The log counts too: SQLite writes there first.
#[derive(PartialEq)]
struct Version([Option<(u64, SystemTime)>; 2]);

impl Version {
    fn of(database: &Path) -> io::Result<Self> {
        let version = |path: &Path| match fs::metadata(path) {
            Ok(found) => Ok(Some((found.len(), found.modified()?))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };

        Ok(Self([version(database)?, version(&log_of(database))?]))
    }

    /// One that every later write changes. A write in the same tick of the clock as the one before it
    /// gets the same time, so this waits until that tick is over.
    fn settled(database: &Path) -> io::Result<Self> {
        let version = Self::of(database)?;
        let written = version.0.iter().flatten().map(|(_, written)| written).max();

        if let Some(age) = written.and_then(|written| written.elapsed().ok()) {
            thread::sleep(CLOCK_TICK.saturating_sub(age));
        }

        Ok(version)
    }
}

/// Copies the database at `source` with its log. The other app may be running and writing to it,
/// and a file and a log from two different moments make a broken database, so a copy during which
/// either changed is made again.
pub(crate) fn copy_database(
    files: &Files,
    source: &Path,
    staged: &Path,
    stop: &CancellationToken,
) -> io::Result<()> {
    files.create_folder(folder_of(staged))?;

    for _ in 0..COPY_ATTEMPTS {
        let before = Version::settled(source)?;
        files.copy(source, staged)?;

        for part in [log_of, shared_memory_of] {
            // The copy of a file cannot be interrupted, but the next one need not begin.
            if stop.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }

            files.copy_if_present(&part(source), &part(staged))?;
        }

        if Version::of(source)? == before {
            return Ok(());
        }

        remove_database(files, staged)?;
    }

    Err(io::Error::other(
        "the database kept changing while it was copied",
    ))
}

/// Makes the prepared copy at `staged` complete on disk, with its key beside it. A manifest that
/// names them is written next, and must never survive a power cut that they do not.
pub(crate) fn finish_copy(
    files: &Files,
    staged: &Path,
    staged_key: &Path,
    key: &DatabaseKey,
    sealer: &dyn Sealer,
) -> io::Result<()> {
    files.remove(&log_of(staged))?;
    files.remove(&shared_memory_of(staged))?;
    files.sync(staged)?;

    seal_database_key(staged_key, key, &KeyFileSealer(sealer)).map_err(|error| match error {
        kisa_db::KeyFileError::Io(error) => error,
        _ => io::Error::other("the key could not be sealed"),
    })
}

/// Drops the import that waits beside `database`, if there is one. A manifest that cannot be read
/// names nothing that can be trusted, so only the manifest itself is removed.
pub(crate) fn discard_waiting(files: &Files, database: &Path) -> io::Result<()> {
    let manifest = Manifest::read(database).ok().flatten();
    let step = manifest.as_ref().and_then(|manifest| manifest.step);

    if matches!(step, Some(Progress::Swapping | Progress::Restoring)) {
        return Err(io::Error::other(
            "only the next start may end an import whose swap has begun",
        ));
    }

    Manifest::remove(files, database)?;

    if let Some(manifest) = manifest {
        remove_database(files, &manifest.staged_database(database))?;
        files.remove(&manifest.staged_key(database))?;
    }

    Ok(())
}

/// Removes staged copies left by an import that never finished: a crash or a quit before its
/// manifest was written. Only for a database without a manifest, so nothing it removes waits to
/// be activated. It matches this database's own staged names exactly, because other databases
/// live in the same folder, and it never fails the start it runs in: leftovers cost disk space
/// only, and the next start tries again.
pub(crate) fn sweep(files: &Files, database: &Path) {
    let prefix = staged_prefix(database);
    let Ok(entries) = fs::read_dir(folder_of(database)) else {
        return;
    };

    for entry in entries.flatten() {
        let is_staged = entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix(&prefix))
                .is_some_and(is_staged_suffix);

        if is_staged {
            let _ = files.remove(&entry.path());
        }
    }
}

/// An import id, alone or with the suffix of one of the files beside the copy.
fn is_staged_suffix(suffix: &str) -> bool {
    let id = ["-wal", "-shm", ".key"]
        .iter()
        .find_map(|part| suffix.strip_suffix(part))
        .unwrap_or(suffix);

    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}
