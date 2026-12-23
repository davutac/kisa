//! `app-settings.json`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use kisa_contracts::AppSettings;

use crate::file_writer::{FileWriter, to_file_json};

/// The settings in memory, for hot paths such as closing a window, and the file behind them.
pub struct AppSettingsFile {
    path: PathBuf,
    writer: FileWriter,
    current: Mutex<AppSettings>,
}

impl AppSettingsFile {
    pub const NAME: &str = "app-settings.json";

    /// Reads the file. A missing or unreadable one gives the defaults.
    pub fn open(path: PathBuf, writer: FileWriter) -> Self {
        let current = read(&path);

        Self {
            path,
            writer,
            current: Mutex::new(current),
        }
    }

    /// Reads the file again, for one that another app may have written to until now.
    pub fn reload(&self) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = read(&self.path);
    }

    pub fn current(&self) -> AppSettings {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// In effect at once, and on disk soon after.
    pub fn set(&self, settings: AppSettings) {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        // Queued under the lock, so two callers cannot leave the older value on disk.
        self.writer
            .write(self.path.clone(), to_file_json(&settings));
        *current = settings;
    }
}

fn read(path: &Path) -> AppSettings {
    fs::read_to_string(path)
        .ok()
        .and_then(|contents| serde_json::from_str(&contents).ok())
        .unwrap_or_default()
}
