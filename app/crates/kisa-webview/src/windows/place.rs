//! What Rune has to be told before it has a visual to put a page in. Without one a message is blank.
#![allow(unsafe_code)]

/// A window that the GPU draws from the start has visuals of Rune's own only with this. Every window
/// after the first is one.
const ALWAYS: (&str, &str) = ("RUNE_RESIZE_SYNC", "on");
/// Without a graphics card, as in most virtual machines, Rune paints by itself or straight into its
/// window. With these it draws as it does elsewhere, only slower.
const WITHOUT_CARD: [(&str, &str); 2] = [
    ("RUNE_CPU_FIRST", "off"),
    ("WGPU_DX12_PRESENTATION_SYSTEM", "visual"),
];

/// Rune reads them when it opens a window. What the user set themselves is left as it is.
pub(super) fn make_room_for_pages() {
    let has_card = rune::gpu::pick::dxgi_has_hardware_adapter() != Some(false);
    let others = WITHOUT_CARD.into_iter().filter(|_| !has_card);

    for (name, value) in std::iter::once(ALWAYS).chain(others) {
        if std::env::var_os(name).is_none() {
            // SAFETY: on Windows this may be called at any time, from any thread.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

pub(super) fn describe() -> String {
    let set = [ALWAYS, WITHOUT_CARD[0], WITHOUT_CARD[1]]
        .map(|(name, _)| std::env::var(name).unwrap_or_default());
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
