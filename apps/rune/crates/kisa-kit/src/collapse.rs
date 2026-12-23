//! Boxes that open and close by size, moving what is beside them.

use crate::island::still;
use rune::{Anim, El, Live, col, el, row};
use std::cell::RefCell;
use std::collections::HashMap;

/// Height 0 to its content's, clipped while it moves: disclosure panels.
///
/// The content stays built while closed, unlike in the Electron app, and is
/// inert then so neither focus nor the pointer reaches it.
pub fn collapsible_height(open: bool, anim: Anim, content: El) -> El {
    let shell = col().w_full().animated_changes();
    let shell = shell.animated_height_auto(open, anim).child(still(content));
    if open { shell } else { shell.inert() }
}

/// Width 0 to `width`, with the content kept at `width` and pushed out to the
/// left: the sidebar. Pass `Anim::INSTANT` for every change that is not an
/// opening or a closing, such as a resize.
pub fn collapsible_width(open: bool, width: f32, anim: Anim, content: El) -> El {
    let shell = row()
        .h_full()
        .justify_end()
        .clip_x()
        .animated_changes()
        .animated_width(if open { width } else { 0.0 }, anim)
        .child(still(content.w(width).h_full()));
    if open { shell } else { shell.inert() }
}

/// Widths that move to what they are given, kept in the state of the view that shows them.
///
/// `animated_width` starts to move with the next frame, and forgets to when the view is built again
/// before that. An `on_mount` that comes with the same change does so: Rune runs it at once and
/// builds the view for it. Use this where one can.
#[derive(Default)]
pub struct Widths(RefCell<HashMap<String, Live<f32>>>);

impl Widths {
    /// `shell` at `width`, which it takes at once as it appears. `key` is its own among these.
    pub fn animate(&self, shell: El, key: &str, width: f32, anim: Anim) -> El {
        let mut widths = self.0.borrow_mut();
        let live = widths
            .entry(key.to_owned())
            .or_insert_with(|| Live::new(width));
        live.set(width);
        shell.live_width(live.smooth_with(anim))
    }

    /// Forgets the boxes that are no longer shown, for a view whose boxes come and go.
    pub fn keep(&self, is_shown: impl Fn(&str) -> bool) {
        self.0.borrow_mut().retain(|key, _| is_shown(key));
    }

    /// `sheet` over `under`, drawn back from its end by `room`: a row that uncovers its buttons.
    ///
    /// The sheet has to be opaque. It lies on top, so nothing of it is ever seen through what it
    /// uncovers, whichever of the two is ahead.
    pub fn uncover(&self, key: &str, room: f32, anim: Anim, under: Option<El>, sheet: El) -> El {
        let end = self.animate(el().key("room").animated_changes(), key, room, anim);
        row()
            .w_full()
            .h_full()
            .children(under)
            .child(sheet.key("sheet").grow(1.0).shrink().min_w(0.0).h_full())
            .child(end.inert())
    }
}
