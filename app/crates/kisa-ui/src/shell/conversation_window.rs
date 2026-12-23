//! The conversation window's frame: a strip to move it by, over the conversation.

use crate::windows::TITLEBAR_HEIGHT;
use kisa_kit::Look;
use rune::{El, col, el};

/// The strip lies over `content`, which starts below it.
pub fn conversation_window(look: Look, content: El) -> El {
    let background = look.theme.background;
    col()
        .w_full()
        .h_full()
        .items_stretch()
        .fill(background)
        .pt(TITLEBAR_HEIGHT)
        .child(
            col()
                .key("conversation")
                .role("main")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .items_stretch()
                .clip_x()
                .clip_y()
                .child(content.grow(1.0).shrink().min_h(0.0)),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(TITLEBAR_HEIGHT)
                .fill(background)
                .window_drag()
                .a11y_hidden(),
        )
}
