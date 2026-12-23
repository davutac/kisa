//! Windows without a graphics card, as in most virtual machines.
//!
//! Rune paints there by itself, or straight into its window, and either way has no visual to put a
//! page in: the message stays blank. It draws as it does elsewhere, only slower, once it is told by
//! name to use the renderer that Windows brings.
#![allow(unsafe_code)]

const SETTING: &str = "WGPU_ADAPTER_NAME";
const RENDERER: &str = "Microsoft Basic Render Driver";

/// Rune reads it when it opens a window. What the user set themselves is left as it is.
pub(super) fn make_room_for_pages() {
    if rune::gpu::pick::dxgi_has_hardware_adapter() == Some(false)
        && std::env::var_os(SETTING).is_none()
    {
        // SAFETY: on Windows this may be called at any time, from any thread.
        unsafe { std::env::set_var(SETTING, RENDERER) };
    }
}

pub(super) fn describe() -> String {
    format!(
        "graphics card: {:?}, asked for: {:?}, Rune: {:?}",
        rune::gpu::pick::dxgi_has_hardware_adapter(),
        std::env::var(SETTING).ok(),
        rune::marks::notes(),
    )
}
