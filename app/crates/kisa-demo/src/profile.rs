//! The directory a demo run keeps its files in.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

use tempfile::TempDir;

#[derive(Debug, thiserror::Error)]
pub enum DemoProfileError {
    #[error("the demo profile could not be set up")]
    NotSetUp(#[from] io::Error),
    /// The app still keeps its files elsewhere, which may be the user's real profile.
    #[error("the app did not take the demo profile")]
    NotTaken,
}

/// A new, empty profile, so demo mode never opens the user's database, settings or window state.
/// It is removed with everything in it by [`remove`](Self::remove), or when it is dropped. No
/// other directory ever is.
#[derive(Debug)]
pub struct DemoProfile {
    directory: TempDir,
}

impl DemoProfile {
    /// Creates the directory and has `take` point the app at it. `take` answers with the directory
    /// the app now keeps its data in, which has to be the profile or inside it.
    ///
    /// Call it before the single-instance lock and before anything reads the data directory. The
    /// app must not start when this fails: going on would open the real profile with the demo's
    /// mail servers in place of the user's.
    pub fn enter(
        take: impl FnOnce(&Path) -> io::Result<PathBuf>,
    ) -> Result<Self, DemoProfileError> {
        // Resolved, since the temporary directory is often reached through a link and the app may
        // hand back the path either way.
        let parent = std::env::temp_dir().canonicalize()?;
        let mut builder = tempfile::Builder::new();
        builder.prefix("kisa-demo-");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }

        let directory = builder.tempdir_in(parent)?;
        let taken = take(directory.path())?;

        if !resolve(&taken)?.starts_with(directory.path()) {
            return Err(DemoProfileError::NotTaken);
        }

        Ok(Self { directory })
    }

    pub fn path(&self) -> &Path {
        self.directory.path()
    }

    /// Removes the profile, once the database is closed. Best effort: a file that cannot be
    /// removed stays in the temporary directory, which the system clears.
    pub fn remove(self) {
        let _ = self.directory.close();
    }
}

/// The path without links, for one whose last parts may not exist yet.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    // With `..` in it, a path can begin with a directory and still lie outside of it.
    if path.components().any(|part| part == Component::ParentDir) {
        return path.canonicalize();
    }

    let mut missing: Vec<OsString> = Vec::new();
    let mut existing = path;

    loop {
        match existing.canonicalize() {
            Ok(mut resolved) => {
                resolved.extend(missing.iter().rev());

                return Ok(resolved);
            }
            Err(failure) if failure.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Err(failure);
                };
                missing.push(name.to_owned());
                existing = parent;
            }
            Err(failure) => return Err(failure),
        }
    }
}
