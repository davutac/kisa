//! `ui-preferences.json`: what the TypeScript app kept in the browser's local storage. The names
//! and meanings belong to the interface; this only keeps text by key.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use crate::file_writer::{FileWriter, to_file_json};

pub struct UiPreferencesFile {
    path: PathBuf,
    writer: FileWriter,
    values: BTreeMap<String, String>,
}

impl UiPreferencesFile {
    pub const NAME: &str = "ui-preferences.json";

    /// Reads the file. A missing or unreadable one is empty.
    pub fn open(path: PathBuf, writer: FileWriter) -> Self {
        let values = fs::read_to_string(&path)
            .ok()
            .and_then(|contents| serde_json::from_str(&contents).ok())
            .unwrap_or_default();

        Self {
            path,
            writer,
            values,
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: &str) {
        if self.get(key) != Some(value) {
            self.values.insert(key.to_owned(), value.to_owned());
            self.save();
        }
    }

    pub fn remove(&mut self, key: &str) {
        if self.values.remove(key).is_some() {
            self.save();
        }
    }

    fn save(&self) {
        self.writer
            .write(self.path.clone(), to_file_json(&self.values));
    }
}
