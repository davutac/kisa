//! Hairlines.

use crate::look::Look;
use rune::{El, Orientation, el};

/// A line across the width it is given.
pub fn separator(look: Look) -> El {
    el().h(1.0)
        .w_full()
        .fill(look.theme.border)
        .role("separator")
}

/// A line down the height of its row.
pub fn vertical_separator(look: Look) -> El {
    el().w(1.0)
        .self_stretch()
        .fill(look.theme.border)
        .role("separator")
        .orientation(Orientation::Vertical)
}
