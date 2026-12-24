//! Buttons in a row, one Tab stop, arrow keys between them.

use crate::look::Look;
use crate::ui::separator::vertical_separator;
use rune::{El, row};

/// Its buttons are [`Button`](crate::ui::button::Button)s of the `Ghost`
/// variant.
pub fn toolbar(name: impl Into<String>, items: impl IntoIterator<Item = El>) -> El {
    row()
        .role("toolbar")
        .label(name)
        .min_w(0.0)
        .items_center()
        .gap(2.0)
        .focus_group()
        .no_focus_follows()
        .children(items)
}

pub fn toolbar_separator(look: Look) -> El {
    vertical_separator(look).h(16.0).mx(4.0).self_center()
}
