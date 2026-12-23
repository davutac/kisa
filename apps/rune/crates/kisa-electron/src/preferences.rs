//! What the Electron app remembered outside the mailbox: the places of its windows, in files that
//! this app reads as they are, and the shortcuts and the sidebar, in the browser's local storage.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::leveldb;

const WINDOW_FILES: [&str; 3] = [
    "window-state.json",
    "thread-window-state.json",
    "attachment-preview-window-state.json",
];
const LOCAL_STORAGE: &str = "Local Storage/leveldb";
/// The packaged app's pages are files. Its records are this, a separator and the name.
const ORIGIN: &[u8] = b"_file://\0";

/// Copies the places of the Electron app's windows to `own_folder`, where there are none yet.
pub fn take_window_places(folder: &Path, own_folder: &Path) {
    for name in WINDOW_FILES {
        let own = own_folder.join(name);

        if !own.exists() {
            // Without one the window opens where a new one does.
            let _ = fs::copy(folder.join(name), own);
        }
    }
}

/// The browser's local storage, by name. `None` when it cannot be read.
pub fn local_storage(folder: &Path) -> Option<BTreeMap<String, String>> {
    let records = leveldb::read(&folder.join(LOCAL_STORAGE)).ok()??;

    Some(
        records
            .iter()
            .filter_map(|(key, value)| Some((text(key.strip_prefix(ORIGIN)?)?, text(value)?)))
            .collect(),
    )
}

/// Chromium writes text as Latin-1 where that holds it, else as UTF-16, and says which first.
fn text(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (1, latin) => Some(latin.iter().copied().map(char::from).collect()),
        (0, wide) => {
            let (units, _) = wide.as_chunks();
            let units = units.iter().copied().map(u16::from_le_bytes);

            char::decode_utf16(units).collect::<Result<_, _>>().ok()
        }
        _ => None,
    }
}
