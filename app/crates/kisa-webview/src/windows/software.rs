//! Windows without a graphics card, as in most virtual machines.
//!
//! Rune paints there by itself, or straight into its window, and either way has no visual to put a
//! page in: the message stays blank. With these it draws as it does elsewhere, only slower.
#![allow(unsafe_code)]

const SETTINGS: [(&str, &str); 3] = [
    ("RUNE_CPU_FIRST", "off"),
    ("WGPU_DX12_PRESENTATION_SYSTEM", "visual"),
    // What it is named for needs a graphics card. But only with it does a window that is drawn by
    // the GPU from the start have visuals of Rune's own.
    ("RUNE_RESIZE_SYNC", "on"),
];

/// Rune reads them when it opens a window. What the user set themselves is left as it is.
pub(super) fn make_room_for_pages() {
    if rune::gpu::pick::dxgi_has_hardware_adapter() != Some(false) {
        return;
    }

    for (name, value) in SETTINGS {
        if std::env::var_os(name).is_none() {
            // SAFETY: on Windows this may be called at any time, from any thread.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

pub(super) fn describe() -> String {
    let set = SETTINGS.map(|(name, _)| std::env::var(name).unwrap_or_default());
    let marks: Vec<_> = rune::marks::marks()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    format!(
        "graphics card: {:?}, set: {set:?}, Rune: {:?} {marks:?}",
        rune::gpu::pick::dxgi_has_hardware_adapter(),
        rune::marks::notes(),
    )
}
