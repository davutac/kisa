//! Covers the window from the moment the app starts to quit.

use super::notice::{Notice, notice};
use kisa_kit::Look;
use kisa_kit::spinner::spinner;
use rune::{El, LiveRegion};

/// Goes last among the window's overlays: above dialogs and toasts. It appears
/// at once, and takes every press so that nothing can be started any more.
pub fn closing(look: Look) -> El {
    notice(
        look,
        Notice {
            picture: spinner(look, 16.0).label("Closing").role("status"),
            title: "Tucking Kisa in",
            description: "Saving your place before lights out",
            how: LiveRegion::Assertive,
        },
        None,
    )
    .key("closing")
    .absolute(0.0, 0.0)
    .hit()
    .busy(true)
}
