//! What the Electron app's installer wrote in the registry. The new app takes its folder, and with it
//! its files, its uninstaller and the place its shortcuts point to. What is left is an entry in
//! Windows' list of apps that would no longer work.

use std::path::PathBuf;

use windows_registry::CURRENT_USER;

/// The name electron-builder makes from `com.kisa.app`.
const ID: &str = "90ca899f-b89c-52a7-9639-99df98b35ddb";
const LISTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const PROGRAM: &str = "Kisa.exe";

pub(super) struct ElectronInstall {
    folder: Option<PathBuf>,
}

impl ElectronInstall {
    pub(super) fn find() -> Option<Self> {
        let is_listed = CURRENT_USER.open(format!(r"{LISTED}\{ID}")).is_ok();
        let own = CURRENT_USER.open(format!(r"Software\{ID}"));

        if !is_listed && own.is_err() {
            return None;
        }

        let folder = own
            .and_then(|key| key.get_string("InstallLocation"))
            .ok()
            .map(PathBuf::from)
            .filter(|folder| folder.join(PROGRAM).is_file());

        Some(Self { folder })
    }

    /// Where it is, if it still is there.
    pub(super) fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    pub(super) fn forget(self) {
        for key in [format!(r"{LISTED}\{ID}"), format!(r"Software\{ID}")] {
            if let Err(error) = CURRENT_USER.remove_tree(&key) {
                tracing::warn!(%error, "an entry of the replaced app stays");
            }
        }
    }
}
