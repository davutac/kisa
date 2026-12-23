//! Swapping a waiting import in, at a start, before the database opens.

use std::io;
use std::path::{Path, PathBuf};

use kisa_db::database_key_path;

use crate::files::{Files, folder_of, with_suffix};
use crate::manifest::{Manifest, ManifestError, Progress};
use crate::staging::{log_of, remove_database, shared_memory_of, sweep};

/// What a start did about a waiting import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    Activated,
    /// The app runs on the database it had before, and nothing had been swapped.
    Dropped,
    /// No import waited.
    None,
    /// The app runs on the database it had before, moved back from the backup.
    Restored,
}

impl Activation {
    /// The message and detail to tell the user, once, when the import they restarted for did not
    /// happen.
    pub fn notice(self) -> Option<(&'static str, &'static str)> {
        const MESSAGE: &str = "The imported database was not activated";

        match self {
            Self::Activated | Self::None => None,
            Self::Dropped => Some((
                MESSAGE,
                "Kisa could not activate it and started with your current database, which was not changed. Import the database again from Settings.",
            )),
            Self::Restored => Some((
                MESSAGE,
                "Activating it failed part-way, so Kisa put your previous database back and started with that. Import the database again from Settings.",
            )),
        }
    }
}

/// The start cannot go on: the database must not be opened, since it and its key may not be a
/// pair. Nothing was deleted, and the next start tries again.
#[derive(Debug, thiserror::Error)]
#[error("Could not import the database")]
pub struct ActivationError {
    /// Missing when the files themselves are in a state that can be neither finished nor undone.
    #[source]
    cause: Option<io::Error>,
}

impl From<io::Error> for ActivationError {
    fn from(error: io::Error) -> Self {
        Self { cause: Some(error) }
    }
}

impl From<ManifestError> for ActivationError {
    fn from(error: ManifestError) -> Self {
        Self {
            cause: match error {
                ManifestError::Io(error) => Some(error),
                ManifestError::Invalid => None,
            },
        }
    }
}

const STUCK: ActivationError = ActivationError { cause: None };

/// Activates the import that waits beside `database`, or carries on or undoes one that an earlier
/// start began. `may_sweep` is false while an import runs, whose copy no manifest names yet.
///
/// A manifest whose contents do not decode names nothing that can be activated, so it is dropped
/// and the app starts with the current database.
pub(crate) fn activate(
    files: &Files,
    database: &Path,
    may_sweep: bool,
) -> Result<Activation, ActivationError> {
    let sweep_leftovers = || {
        if may_sweep {
            sweep(files, database);
        }
    };

    let manifest = match Manifest::read(database) {
        Ok(Some(manifest)) => manifest,
        Ok(None) => {
            sweep_leftovers();
            return Ok(Activation::None);
        }
        Err(ManifestError::Invalid) => {
            Manifest::remove(files, database)?;
            sweep_leftovers();
            return Ok(Activation::Dropped);
        }
        Err(error) => return Err(error.into()),
    };

    let swap = Swap::new(files, database, &manifest);
    let activation = match manifest.step {
        Some(step) => swap.run(&manifest, step)?,
        None => swap.run_unrecorded()?,
    };

    if activation != Activation::Activated {
        sweep_leftovers();
    }

    Ok(activation)
}

struct Swap<'a> {
    files: &'a Files,
    database: &'a Path,
    key: PathBuf,
    staged_database: PathBuf,
    staged_key: PathBuf,
    backup: PathBuf,
}

impl<'a> Swap<'a> {
    fn new(files: &'a Files, database: &'a Path, manifest: &Manifest) -> Self {
        Self {
            files,
            database,
            key: database_key_path(database),
            staged_database: manifest.staged_database(database),
            staged_key: manifest.staged_key(database),
            backup: manifest.backup_folder(database),
        }
    }

    /// A failure before the swap drops the import; a failure during it restores the backup. A
    /// crash is neither: a start that finds `Swapping` with the staged files still there carries
    /// the swap on.
    fn run(&self, manifest: &Manifest, step: Progress) -> Result<Activation, ActivationError> {
        let mut step = step;

        if step == Progress::Pending {
            if !self.has_staged_files()? {
                self.drop_unswapped()?;
                return Ok(Activation::Dropped);
            }

            let begun = self.begin(manifest);
            if let Err(error) = &begun {
                tracing::warn!(%error, "could not begin to activate a database import");
            }

            // What is on disk decides, not where this was when it failed.
            step = self.recorded_step()?;

            if begun.is_err() && step == Progress::Pending {
                self.drop_unswapped()?;
                return Ok(Activation::Dropped);
            }
        }

        if step == Progress::Swapping {
            if self.has_staged_files()? {
                match self.swap_in() {
                    Ok(()) => {
                        self.finish()?;
                        return Ok(Activation::Activated);
                    }
                    Err(error) => tracing::warn!(%error, "could not swap in a database import"),
                }
            }

            // The swap cannot be completed. Going back needs the whole backup: a file missing here
            // would be mistaken for one already moved back.
            let has_backup = self.backup_of(self.database).try_exists()?
                && self.backup_of(&self.key).try_exists()?;

            if !has_backup || self.recorded_step()? != Progress::Swapping {
                return Err(STUCK);
            }

            self.remove_unfinished_replacements()?;
            self.record(manifest, Progress::Restoring)?;
            step = Progress::Restoring;
        }

        if step != Progress::Restoring {
            return Err(STUCK);
        }

        self.restore()?;

        Ok(Activation::Restored)
    }

    /// For a manifest from before steps were recorded. How far it got is unknown, so it keeps the
    /// rules it was written under: the swap is run (again), and the only import ever dropped is
    /// one whose staged files are gone while its backup folder, made before anything is swapped,
    /// does not exist.
    fn run_unrecorded(&self) -> Result<Activation, ActivationError> {
        if !self.has_staged_files()? {
            if self.backup.try_exists()? {
                return Err(STUCK);
            }

            Manifest::remove(self.files, self.database)?;
            return Ok(Activation::Dropped);
        }

        self.back_up()?;
        self.swap_in()?;
        self.finish()?;

        Ok(Activation::Activated)
    }

    fn has_staged_files(&self) -> io::Result<bool> {
        Ok(self.staged_database.try_exists()? && self.staged_key.try_exists()?)
    }

    /// The step the manifest on disk records now.
    fn recorded_step(&self) -> Result<Progress, ActivationError> {
        Manifest::read(self.database)?
            .and_then(|manifest| manifest.step)
            .ok_or(STUCK)
    }

    fn record(&self, manifest: &Manifest, step: Progress) -> io::Result<()> {
        let mut manifest = manifest.clone();
        manifest.step = Some(step);
        manifest.write(self.files, self.database)
    }

    fn begin(&self, manifest: &Manifest) -> io::Result<()> {
        self.back_up()?;
        self.remove_unfinished_replacements()?;
        self.record(manifest, Progress::Swapping)
    }

    /// The database and its key first: without them nothing can be put back.
    fn active_files(&self) -> [PathBuf; 4] {
        [
            self.database.to_owned(),
            self.key.clone(),
            log_of(self.database),
            shared_memory_of(self.database),
        ]
    }

    fn backup_of(&self, active: &Path) -> PathBuf {
        self.backup.join(active.file_name().unwrap_or_default())
    }

    /// Ends with the backup safely on disk: what follows removes the originals.
    fn back_up(&self) -> io::Result<()> {
        self.files.create_folder(&self.backup)?;
        self.files.restrict_folder(&self.backup)?;

        for active in self.active_files() {
            self.back_up_file(&active)?;
        }

        self.files.sync_folder(&self.backup)?;
        self.files.sync_folder(folder_of(&self.backup))?;
        self.files.sync_folder(folder_of(self.database))
    }

    /// A backup file that exists is complete and is never written again: once the swap has run,
    /// the active file is the imported one, and overwriting would destroy the only copy of the
    /// original. So the copy is made under another name and takes the real one only when it is
    /// whole; a copy cut short by a crash is left under that other name and simply made again.
    fn back_up_file(&self, active: &Path) -> io::Result<()> {
        let backup = self.backup_of(active);

        if backup.try_exists()? {
            return Ok(());
        }

        let partial = with_suffix(&backup, ".partial");

        match self.files.copy(active, &partial) {
            Ok(()) => {}
            Err(error) => {
                self.files.remove(&partial)?;

                return if error.kind() == io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(error)
                };
            }
        }

        self.files.sync(&partial)?;
        self.files.rename(&partial, &backup)
    }

    /// Copies left by a replace that was cut short. One can be as large as the database, and the
    /// step is written next: on a full disk that write needs the room.
    fn remove_unfinished_replacements(&self) -> io::Result<()> {
        self.files.remove(&replacement_of(self.database))?;
        self.files.remove(&replacement_of(&self.key))
    }

    /// The old log goes first: SQLite would read it into whatever database it is beside.
    fn swap_in(&self) -> io::Result<()> {
        self.files.remove(&log_of(self.database))?;
        self.files.remove(&shared_memory_of(self.database))?;
        self.replace(&self.staged_database, self.database)?;
        self.replace(&self.staged_key, &self.key)?;
        self.files.sync_folder(folder_of(self.database))
    }

    /// Copied, not moved, so that a swap cut short can be run again from the start.
    fn replace(&self, staged: &Path, active: &Path) -> io::Result<()> {
        let next = replacement_of(active);
        self.files.remove(&next)?;
        self.files.copy(staged, &next)?;
        self.files.sync(&next)?;
        self.files.remove(active)?;
        self.files.rename(&next, active)
    }

    fn finish(&self) -> io::Result<()> {
        Manifest::remove(self.files, self.database)?;
        // The import is active. What cannot be removed now is swept away at the next start.
        let _ = remove_database(self.files, &self.staged_database);
        let _ = self.files.remove(&self.staged_key);

        Ok(())
    }

    /// Ends an import that swapped nothing: the current database and key are as they were. Its
    /// backup, if one was begun, only copies files that are still in place, so it goes too; on a
    /// full disk that room is what was missing.
    fn drop_unswapped(&self) -> io::Result<()> {
        Manifest::remove(self.files, self.database)?;
        // Leaving it costs disk space only.
        let _ = self.files.remove_folder(&self.backup);

        Ok(())
    }

    /// Moves the backup back over the active files. Moved, not copied: a full disk is the likely
    /// reason to be here, and a copy needs the room that is missing. A backup file that is gone
    /// has already been moved back by an earlier run, which is why this is only entered once
    /// `Restoring` is recorded. An active log is never removed: on a second run it is the restored
    /// one, and it can hold changes the database file does not.
    fn restore(&self) -> io::Result<()> {
        for active in self.active_files() {
            let backup = self.backup_of(&active);

            if backup.try_exists()? {
                self.files.rename(&backup, &active)?;
            }
        }

        // A file moved between two folders is safely moved once both are synced.
        self.files.sync_folder(folder_of(self.database))?;
        if self.backup.try_exists()? {
            self.files.sync_folder(&self.backup)?;
        }

        Manifest::remove(self.files, self.database)?;
        // It stays if anything is left in it, or is already gone.
        let _ = self.files.remove_empty_folder(&self.backup);

        Ok(())
    }
}

fn replacement_of(active: &Path) -> PathBuf {
    with_suffix(active, ".next-import")
}
