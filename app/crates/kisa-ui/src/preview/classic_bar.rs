//! A scroll bar that always shows and has its own lane beside the content, as
//! macOS draws one when a mouse is connected or the user asks for it. The kit's
//! bar floats over the content and hides; see `kisa_kit::ui::scroll_area`.

use kisa_kit::Look;
use rune::{Drag, El, Live, Phase, ScrollPos, Tx, el};
use rune_headless::scroll_bar::{offset_from_thumb, thumb_along};
use std::cell::Cell;
use std::rc::Rc;

pub(crate) const LANE: f32 = 11.0;
const INSET: f32 = 3.0;
const THUMB: f32 = 6.0;
const SHORTEST: f32 = 16.0;
/// How much of the viewport a press beside the thumb scrolls.
const PAGE: f32 = 0.875;

/// A handle: a clone is the same bar.
#[derive(Clone)]
pub(crate) struct ClassicBar {
    at: Rc<Cell<Option<ScrollPos>>>,
    held: Rc<Cell<bool>>,
    thumb: Live<[f32; 4]>,
}

impl Default for ClassicBar {
    fn default() -> Self {
        Self {
            at: Rc::default(),
            held: Rc::default(),
            thumb: Live::new([INSET, INSET, THUMB, 0.0]),
        }
    }
}

impl ClassicBar {
    pub fn follow(&self, at: ScrollPos) {
        self.at.set(Some(at));
        let thumb = thumb_along(at, at.viewport[1] - 2.0 * INSET, SHORTEST, 1, 0.0);
        self.thumb
            .set([INSET, INSET + thumb.offset, THUMB, thumb.length]);
    }

    fn dragged(&self, key: &str, event: &mut Drag, tx: &mut Tx) {
        tx.live_only();
        let Some(at) = self.at.get().filter(|at| at.max[1] > 0.0) else {
            return;
        };
        let track = at.viewport[1] - 2.0 * INSET;
        let thumb = thumb_along(at, track, SHORTEST, 1, 0.0);
        let along = event.y - INSET;
        match event.phase {
            Phase::Down if thumb.contains(along) => {
                event.data = along - thumb.offset;
                self.held.set(true);
            }
            Phase::Down => {
                let way = if along < thumb.offset { -PAGE } else { PAGE };
                let to = at.offset[1] + way * at.viewport[1];
                tx.scroll_to_y(key, to.clamp(0.0, at.max[1]));
            }
            Phase::Move if self.held.get() => {
                let (shown, max, from) = (at.viewport[1], at.max[1], at.offset[1]);
                let to = along - event.data;
                let to = offset_from_thumb(shown, max, from, track, to, SHORTEST, 0.0);
                tx.scroll_to_y(key, to);
            }
            Phase::Move => {}
            Phase::Up => self.held.set(false),
        }
    }

    /// The lane beside the scroller keyed `key`.
    pub fn view(&self, look: Look, key: &str) -> El {
        let bar = self.clone();
        let scrolled = key.to_owned();
        el().key("classic-scroll-bar")
            .w(LANE)
            .h_full()
            .fill(look.theme.background)
            .wheel_scrolls(key)
            .on_drag_any(move |event: &mut Drag, tx: &mut Tx| bar.dragged(&scrolled, event, tx))
            .child(
                el().live_rect(&self.thumb)
                    .radius(THUMB / 2.0)
                    .fill(look.theme.border),
            )
            .a11y_hidden()
    }
}
