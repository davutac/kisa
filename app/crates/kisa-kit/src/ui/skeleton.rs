//! Stand-ins for what is still loading.

use crate::look::Look;
use crate::motion::pulse;
use rune::{El, el};

/// A muted block that breathes. Give it a size.
pub fn skeleton(look: Look, radius: f32) -> El {
    // A new key when animations are switched, so that a running loop does not
    // live on. It is on the inside, for siblings to need no keys of their own.
    let block = el()
        .key(if look.motion.off() { "still" } else { "moving" })
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(radius)
        .fill(look.theme.muted);
    el().child(pulse(block, look.motion)).inert().a11y_hidden()
}
