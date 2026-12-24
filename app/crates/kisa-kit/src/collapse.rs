//! Boxes that open and close by size, moving what is beside them.

use crate::island::{fade, still};
use crate::look::Look;
use crate::motion::{TW, secs};
use rune::{Anim, El, Live, Transition, col, el, row};
use std::cell::{Cell, RefCell};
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

/// The place of something that is there only at times: a row of a form, a notice. Its room opens and
/// closes while what is in it fades. The place itself has to be there always, or it would have
/// nothing to open from, and nothing may stand between it and its neighbours that shows without it.
///
/// Not for a web view, which cannot fade.
pub fn unfold(look: Look, key: impl Into<String>, content: Option<El>) -> El {
    let is_open = content.is_some();
    let content = content.map(|content| {
        let shell = col().key("unfolded").w_full().items_stretch();
        fade(shell, look.motion.css_transition(secs::DEFAULT), content)
    });
    let place = col()
        .key(key.into())
        .w_full()
        .items_stretch()
        .animated_changes()
        // What is there from the start comes with the place.
        .mount_whole()
        .transition(Transition::none())
        .animated_height_auto(is_open, look.motion.css_safe(secs::DEFAULT, TW))
        .children(content);
    if is_open { place } else { place.inert() }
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
pub struct Widths {
    shown: RefCell<HashMap<String, Width>>,
    made: Cell<u64>,
}

/// One box's width among [`Widths`].
#[derive(Clone)]
pub struct Width {
    live: Live<f32>,
    number: u64,
}

impl Widths {
    /// `shell` at `width`, which it takes at once as it appears. `key` is its own among these.
    pub fn animate(&self, shell: El, key: &str, width: f32, anim: Anim) -> El {
        self.move_to(key, width).size(shell, anim)
    }

    /// Sends the box `key` to `width`. A view that keeps its boxes with `rune::memo` calls this for
    /// every build, outside of what it keeps, and puts the box's [`number`](Width::number) in the
    /// version.
    pub fn move_to(&self, key: &str, width: f32) -> Width {
        let mut shown = self.shown.borrow_mut();
        if let Some(found) = shown.get(key) {
            found.live.set(width);
            return found.clone();
        }
        self.made.set(self.made.get() + 1);
        let new = Width {
            live: Live::new(width),
            number: self.made.get(),
        };
        shown.insert(key.to_owned(), new.clone());
        new
    }

    /// Forgets the boxes that are no longer shown, for a view whose boxes come and go.
    pub fn keep(&self, is_shown: impl Fn(&str) -> bool) {
        self.shown.borrow_mut().retain(|key, _| is_shown(key));
    }
}

impl Width {
    /// Tells this box from an earlier one of the same key, which moved by another value.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// `shell` as wide as this.
    pub fn size(&self, shell: El, anim: Anim) -> El {
        shell.live_width(self.live.smooth_with(anim))
    }

    /// `sheet` over `under`, drawn back from its end by this width: a row that uncovers its buttons.
    ///
    /// The sheet has to be opaque. It lies on top, so nothing of it is ever seen through what it
    /// uncovers, whichever of the two is ahead.
    pub fn uncover(&self, anim: Anim, under: Option<El>, sheet: El) -> El {
        let end = self.size(el().key("room").animated_changes(), anim);
        row()
            .w_full()
            .h_full()
            .children(under)
            .child(sheet.key("sheet").grow(1.0).shrink().min_w(0.0).h_full())
            .child(end.inert())
    }
}
