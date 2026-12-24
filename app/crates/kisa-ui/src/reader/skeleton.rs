//! What stands where a conversation will be until it can be seen: the whole page while the engine reads
//! it, then the body of a message while its web view draws.
//!
//! It has the measures of what it stands for, so that nothing moves when that takes its place. It lies
//! over it and fades out, since a web view cannot fade in.

use super::bodies::REVEAL;
use super::message;
use crate::windows::{MAIN, TITLEBAR_HEIGHT, WindowId};
use kisa_kit::Look;
use kisa_kit::island::presence;
use kisa_kit::motion::TW;
use kisa_kit::paint::radius;
use kisa_kit::ui::skeleton::skeleton;
use kisa_webview::MIN_HEIGHT;
use rune::{El, LiveRegion, Transition, col, el, row};

/// The labels, and the space above them in the main window.
const LABELS: f32 = 48.0;
const ABOVE: f32 = 4.0;
/// The card at the top of a conversation window.
const WINDOW_CARD: f32 = 60.0;
/// A message's header, From and To.
const HEADER: f32 = 65.0;
/// Under the last message.
const BOTTOM: f32 = 16.0;
/// From one line of a body to the next, and how thick one is.
const LINE: f32 = 24.0;
const THICK: f32 = 10.0;
/// How far each line of a body reaches. A few are enough to say that there will be text.
const REACH: [f32; 3] = [0.6, 0.72, 0.36];

/// Puts `content` over all of its parent. It is there at once and fades out when it goes.
pub fn cover(look: Look, key: &str, content: El) -> El {
    let shell = el()
        .key(key.to_owned())
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .clip_y()
        .inert();
    presence(
        shell,
        Transition::asymmetric(Transition::none(), Transition::opacity()),
        look.motion.css_ease(REVEAL, TW),
        content,
    )
}

/// How much is left of the window for the last of `count` messages, when the others are collapsed.
pub fn room(win: WindowId, count: usize) -> f32 {
    let Some(window) = rune::memo::window_height() else {
        return MIN_HEIGHT;
    };
    let top = TITLEBAR_HEIGHT + LABELS + if win == MAIN { ABOVE } else { WINDOW_CARD };
    let headers = count.max(1) as f32 * (HEADER + 1.0);
    (window - top - headers - BOTTOM).max(MIN_HEIGHT)
}

/// The text of a message, in a place this high.
pub fn body(look: Look, height: f32) -> El {
    let lines = REACH.map(|reach| {
        let line = skeleton(look, radius::SM).h(THICK).w_frac(reach);
        row().w_full().h(LINE).items_center().child(line)
    });
    col()
        .w_full()
        .h(height)
        .px(message::INSET)
        .py(message::INSET)
        .children(lines)
}

/// The whole conversation, of which only the number of messages is known.
pub fn conversation(look: Look, win: WindowId, count: usize) -> El {
    let card = look.theme.card;
    let title = (win != MAIN).then(|| {
        el().h(WINDOW_CARD)
            .fill(card)
            .corners([radius::XL, radius::XL, 0.0, 0.0])
    });
    let labels = el().h(LABELS).fill(card);
    let labels = if win == MAIN {
        labels.corners([radius::XL, radius::XL, 0.0, 0.0]).mt(ABOVE)
    } else {
        labels
    };
    // More than a window holds need not be drawn.
    let headers = (0..count.clamp(1, 30)).map(|_| {
        row()
            .h(HEADER)
            .items_start()
            .gap(12.0)
            .px(message::INSET)
            .py(12.0)
            .fill(card)
            .child(skeleton(look, radius::LG).size(32.0, 32.0).mt(4.0))
            .child(skeleton(look, radius::SM).size(180.0, THICK).mt(15.0))
    });
    let text = body(look, room(win, count))
        .fill(card)
        .corners([0.0, 0.0, radius::XL, radius::XL]);
    let page = col()
        .w_full()
        .items_stretch()
        .gap(1.0)
        .px(message::SIDE)
        .fill(look.theme.background)
        .children(title)
        .child(labels)
        .children(headers)
        .child(text.mt(-1.0));
    cover(look, "conversation-loading", page)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(look.theme.background)
        .role("status")
        .label("Untangling the conversation…")
        .live_region(LiveRegion::Polite)
}
