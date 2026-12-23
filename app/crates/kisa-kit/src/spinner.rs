//! `Loader2Icon` turning once a second.

use crate::icons::lucide::LOADER_2;
use crate::look::Look;
use rune::{El, icon};

/// The spinner beside text that says what is loading. It goes on under the
/// system's reduced motion and stands still with animations off. Colour it
/// with `.color`; give it `.label` and `.role("status")` when nothing beside
/// it speaks for it.
pub fn spinner(look: Look, size: f32) -> El {
    let art = icon(&LOADER_2, size);
    // Keyed apart: an element that keeps its key while losing a loop winds down
    // over 0.18 s, where Kisa swaps the picture.
    match look.motion.spin() {
        Some(spin) => art.key("spinner").looping(spin),
        None => art.key("spinner-still"),
    }
}
