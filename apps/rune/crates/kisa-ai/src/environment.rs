//! The variables the tools run with, and where the tools are.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Vars = HashMap<OsString, OsString>;

/// What separates the folders in `PATH`.
const SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

/// The variables tools are given. An app started from the Finder has a bare `PATH`, so the one of
/// the user's login shell is put in front of it before the first tool runs. Windows has no such
/// shell, and there it is the folders that installers of these tools use.
///
/// Variables can hold keys, so `Debug` shows none.
pub struct ToolEnvironment(Vars);

impl ToolEnvironment {
    pub fn of_this_process() -> Self {
        Self::from_vars(std::env::vars_os())
    }

    /// Exactly these variables and none of this process's, for tests. `SHELL` is the shell asked
    /// for its `PATH`.
    pub fn from_vars(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        Self(
            vars.into_iter()
                .map(|(name, value)| (canonical(name), value))
                .collect(),
        )
    }

    /// Where npm, Node, pnpm, Bun and the tools' own installers put programs on Windows.
    pub(crate) fn usual_folders(&self) -> Option<String> {
        let under = |variable: &str, folder: &str| {
            let root = self.0.get(OsStr::new(variable))?.to_str()?;

            (!root.is_empty()).then(|| format!("{root}\\{folder}"))
        };
        let folders: Vec<_> = [
            under("APPDATA", "npm"),
            under("LOCALAPPDATA", "Programs\\nodejs"),
            under("LOCALAPPDATA", "pnpm"),
            under("USERPROFILE", ".local\\bin"),
            under("USERPROFILE", ".bun\\bin"),
        ]
        .into_iter()
        .flatten()
        .collect();

        (!folders.is_empty()).then(|| folders.join(";"))
    }

    /// The variables as they are, which is what the login shell itself runs with.
    pub(crate) fn inherited(&self) -> Variables {
        Variables(Arc::new(self.0.clone()))
    }

    pub(crate) fn with_login_path(&self, login_path: Option<&str>) -> Variables {
        let mut vars = self.0.clone();
        let inherited = vars.get(OsStr::new("PATH")).and_then(|path| path.to_str());

        if let Some(path) = merge_paths(login_path, inherited) {
            vars.insert("PATH".into(), path.into());
        }

        Variables(Arc::new(vars))
    }
}

impl fmt::Debug for ToolEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ToolEnvironment(..)")
    }
}

/// What one tool is started with.
#[derive(Clone)]
pub(crate) struct Variables(Arc<Vars>);

impl Variables {
    pub fn iter(&self) -> impl Iterator<Item = (&OsString, &OsString)> {
        self.0.iter()
    }

    /// A variable that is set to something.
    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.0
            .get(OsStr::new(name))
            .map(OsString::as_os_str)
            .filter(|value| !value.is_empty())
    }

    /// Finds a program on `PATH`. Relative entries are skipped: they would mean whatever folder
    /// Kisa happens to run in.
    pub fn find(&self, program: &str) -> Option<PathBuf> {
        if Path::new(program).is_absolute() {
            return self.with_extension(PathBuf::from(program));
        }

        std::env::split_paths(self.get("PATH")?)
            .filter(|folder| folder.is_absolute())
            .find_map(|folder| self.with_extension(folder.join(program)))
    }

    /// The program of this name in its folder. On Windows its extension is usually left out, and a
    /// file without one is not a program: npm puts a script for other shells beside its `.cmd`.
    fn with_extension(&self, path: PathBuf) -> Option<PathBuf> {
        if !cfg!(windows) || path.extension().is_some() {
            return Some(path).filter(|path| is_executable(path));
        }

        self.get("PATHEXT")
            .and_then(OsStr::to_str)
            .unwrap_or(".COM;.EXE;.BAT;.CMD")
            .split(';')
            .filter_map(|extension| extension.strip_prefix('.'))
            .map(|extension| path.with_extension(extension.to_lowercase()))
            .find(|path| is_executable(path))
    }
}

/// Windows does not tell apart the case of names, and spells this one `Path`.
fn canonical(name: OsString) -> OsString {
    if cfg!(windows) {
        name.to_ascii_uppercase()
    } else {
        name
    }
}

/// Both lists, without repeats, the preferred one first.
fn merge_paths(preferred: Option<&str>, inherited: Option<&str>) -> Option<String> {
    let mut entries: Vec<&str> = Vec::new();

    for entry in [preferred, inherited]
        .into_iter()
        .flatten()
        .flat_map(|path| path.split(SEPARATOR))
        .map(str::trim)
    {
        if !entry.is_empty() && !entries.contains(&entry) {
            entries.push(entry);
        }
    }

    (!entries.is_empty()).then(|| entries.join(&SEPARATOR.to_string()))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
