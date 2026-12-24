//! The interface's preferences, in their file.

use kisa_settings::UiPreferencesFile;
use kisa_ui::prefs::PrefsStore;

pub struct FilePrefs(pub UiPreferencesFile);

impl PrefsStore for FilePrefs {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).map(str::to_owned)
    }

    fn set(&mut self, key: &str, value: &str) {
        self.0.set(key, value);
    }

    fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }
}
