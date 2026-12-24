//! The one record of an import that waits for a restart, and of how far swapping it in has got.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::files::{Files, folder_of, with_suffix};

/// How far activation has got, so that a start that finds it knows what the files on disk are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Progress {
    /// Nothing is swapped. The current database and key are whole.
    Pending,
    /// The backup is complete and the swap has begun, so the active database and key may no longer
    /// be a pair. The backup is never made again.
    Swapping,
    /// The swap failed and the backup is being moved back.
    Restoring,
}

#[derive(Clone, Serialize, Deserialize)]
enum Format {
    #[serde(rename = "kisa-database-import")]
    DatabaseImport,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    backup_directory: String,
    database_file: String,
    format: Format,
    key_file: String,
    /// Missing in a manifest written before steps were recorded. Nothing is known about how far
    /// that one got, so it is never dropped or restored on that account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) step: Option<Progress>,
    version: u8,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ManifestError {
    /// Its contents name nothing that can be trusted.
    #[error("the import manifest is not valid")]
    Invalid,
    /// It could not be read now, and may be a good one.
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl Manifest {
    const VERSION: u8 = 1;

    /// For a new import into the database at `database`.
    pub(crate) fn new(database: &Path) -> Self {
        let id = Uuid::new_v4();
        let database_file = format!("{}{id}", staged_prefix(database));

        Self {
            backup_directory: format!("before-import-{id}"),
            key_file: format!("{database_file}.key"),
            database_file,
            format: Format::DatabaseImport,
            step: Some(Progress::Pending),
            version: Self::VERSION,
        }
    }

    pub(crate) fn path(database: &Path) -> PathBuf {
        with_suffix(database, ".pending-import.json")
    }

    /// The manifest beside `database`, if an import waits.
    pub(crate) fn read(database: &Path) -> Result<Option<Self>, ManifestError> {
        let contents = match fs::read(Self::path(database)) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let manifest: Self =
            serde_json::from_slice(&contents).map_err(|_| ManifestError::Invalid)?;

        if manifest.is_for(database) {
            Ok(Some(manifest))
        } else {
            Err(ManifestError::Invalid)
        }
    }

    /// The staged files and the backup folder are named from one import id. Activation deletes
    /// that folder on a drop and moves files out of it on a restore, so a manifest that names
    /// another import's backup is refused.
    fn is_for(&self, database: &Path) -> bool {
        let name = &self.database_file;
        let is_plain_name = Path::new(name)
            .file_name()
            .is_some_and(|file_name| file_name == name.as_str());

        self.version == Self::VERSION
            && is_plain_name
            && name
                .strip_prefix(&staged_prefix(database))
                .is_some_and(|id| {
                    !id.is_empty()
                        && self.key_file == format!("{name}.key")
                        && self.backup_directory == format!("before-import-{id}")
                })
    }

    /// Renamed over the old one, never removed first: with no manifest at all, the next start
    /// would sweep the staged copy away, beside a database that may be half swapped.
    pub(crate) fn write(&self, files: &Files, database: &Path) -> io::Result<()> {
        let mut contents = serde_json::to_vec_pretty(self)?;
        contents.push(b'\n');

        files.replace(&Self::path(database), &contents)
    }

    /// Always before the files it names: one left pointing at files already removed would hold up
    /// every later start.
    pub(crate) fn remove(files: &Files, database: &Path) -> io::Result<()> {
        files.remove(&Self::path(database))?;
        files.sync_folder(folder_of(database))
    }

    pub(crate) fn staged_database(&self, database: &Path) -> PathBuf {
        folder_of(database).join(&self.database_file)
    }

    pub(crate) fn staged_key(&self, database: &Path) -> PathBuf {
        folder_of(database).join(&self.key_file)
    }

    pub(crate) fn backup_folder(&self, database: &Path) -> PathBuf {
        folder_of(database)
            .join("backups")
            .join(&self.backup_directory)
    }
}

/// What the names of this database's staged copies start with.
pub(crate) fn staged_prefix(database: &Path) -> String {
    let name = database.file_name().unwrap_or_default().to_string_lossy();
    format!("{name}.import-")
}
