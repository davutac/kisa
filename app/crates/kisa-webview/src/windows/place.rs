//! What Rune has to be told before it has a visual to put a page in. Without one a message is blank.
#![allow(unsafe_code)]

/// Only a window that the GPU draws from the start, into visuals of Rune's own, has a place for a
/// page on every PC. Left alone, Rune paints the first window by itself until the GPU is ready, and
/// a page finds no place there afterwards. Without a graphics card it draws straight into the
/// window.
const SETTINGS: [(&str, &str); 3] = [
    ("RUNE_CPU_FIRST", "off"),
    ("RUNE_RESIZE_SYNC", "on"),
    ("WGPU_DX12_PRESENTATION_SYSTEM", "visual"),
];

/// Rune reads them when it opens a window. What the user set themselves is left as it is.
pub(super) fn make_room_for_pages() {
    for (name, value) in SETTINGS {
        if std::env::var_os(name).is_none() {
            // SAFETY: on Windows this may be called at any time, from any thread.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

pub(super) fn describe() -> String {
    let set = SETTINGS.map(|(name, _)| std::env::var(name).unwrap_or_default());
    format!("set: {set:?}, Rune: {:?}", rune::marks::notes())
}
