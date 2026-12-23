//! Where the mailbox stands: the way to it, and its own name last.

use crate::font;
use crate::icons;
use crate::icons::lucide::CHEVRON_RIGHT;
use crate::look::Look;
use rune::{El, row, text};

/// `parts` are the steps, each built with [`crumb`] or by the caller; a
/// chevron goes between them.
pub fn breadcrumb(look: Look, parts: impl IntoIterator<Item = El>) -> El {
    let mut list = row()
        .role("navigation")
        .label("breadcrumb")
        .min_w(0.0)
        .items_center()
        .gap(6.0);
    for (at, part) in parts.into_iter().enumerate() {
        if at > 0 {
            list = list.child(
                icons::stroke(&CHEVRON_RIGHT, 14.0, 2.0)
                    .color(look.theme.muted_foreground)
                    .a11y_hidden(),
            );
        }
        list = list.child(part);
    }
    list
}

/// A step that leads nowhere. The last one, where the user is, is `here`.
pub fn crumb(look: Look, label: &str, here: bool) -> El {
    text(label.to_owned())
        .font(font::XS_RELAXED)
        .color(if here {
            look.theme.foreground
        } else {
            look.theme.muted_foreground
        })
        .truncate()
        .min_w(0.0)
}
