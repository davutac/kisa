//! Windows without a graphics card, as in most virtual machines.
//!
//! Rune paints there by itself, or straight into its window, and either way has no visual to put a
//! page in. The message stays blank, and as nothing of it is ever drawn, it never learns of a new
//! width either. Rune can draw as it does elsewhere, only slower, when it is told to.
#![allow(unsafe_code)]

const SETTINGS: [(&str, &str); 2] = [
    ("RUNE_CPU_FIRST", "off"),
    ("WGPU_DX12_PRESENTATION_SYSTEM", "visual"),
];

/// Rune reads both when it opens a window. What the user set themselves is left as it is.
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
    format!(
        "graphics card: {:?}, set: {set:?}, Rune: {:?}",
        rune::gpu::pick::dxgi_has_hardware_adapter(),
        rune::marks::notes(),
    )
}
