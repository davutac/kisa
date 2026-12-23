//! A person's or an account's initials.

use crate::font;
use crate::look::Look;
use crate::paint::radius;
use rune::{El, row, text};

/// `side` is 32, 40 or 24. It says nothing to a screen reader: the name is
/// always beside it.
pub fn avatar(look: Look, initials: &str, side: f32) -> El {
    let theme = look.theme;
    row()
        .w(side)
        .h(side)
        .center()
        .radius(radius::LG)
        .fill(theme.muted)
        .a11y_hidden()
        .child(
            text(initials.to_owned())
                .font(if side <= 24.0 { font::XS } else { font::SM })
                .color(theme.muted_foreground)
                .unselectable(),
        )
}
