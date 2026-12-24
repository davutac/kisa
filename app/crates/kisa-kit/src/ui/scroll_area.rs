//! A scroller with Kisa's own scroll bar: a thin thumb that floats over the
//! content and shows only while it scrolls.
//!
//! Rune draws no scroll bar itself. This one lives in `Live` values, so that
//! scrolling moves it without a single view commit.

use crate::look::Look;
use crate::motion::{TW, secs};
use crate::theme::pct;
use rune::{Color, Drag, El, Live, Phase, ScrollPos, Tx, col, el};
use rune_headless::scroll_bar::{offset_from_thumb, thumb_along};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const LANE: f32 = 10.0;
const PADDING: f32 = 2.0;
const THUMB: f32 = LANE - 2.0 * PADDING;
const SHORTEST: f32 = 16.0;
/// How long the bar stays after the last movement.
const LINGER: Duration = Duration::from_millis(600);
/// How much of the viewport a press beside the thumb scrolls.
const PAGE: f32 = 0.875;
const SHOW: f32 = 0.1;
const HIDE: f32 = 0.2;

/// Which thumb a scroller has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarLook {
    /// The mailbox: `foreground/25`, darker under the pointer.
    Overlay,
    /// Every other scroller, whose thumb has the colour of a border.
    Plain,
}

/// The bar of one scroller. Keep it beside the scroller's other state. It is
/// a handle: a clone is the same bar.
#[derive(Clone)]
pub struct ScrollBar {
    at: Rc<Cell<Option<ScrollPos>>>,
    held: Rc<Cell<bool>>,
    thumb: Live<[f32; 4]>,
    opacity: Live<f32>,
}

impl Default for ScrollBar {
    fn default() -> Self {
        Self {
            at: Rc::default(),
            held: Rc::default(),
            thumb: Live::new([PADDING, PADDING, THUMB, 0.0]),
            opacity: Live::new(0.0),
        }
    }
}

impl ScrollBar {
    fn follow(&self, at: ScrollPos) {
        let before = self.at.replace(Some(at));
        let thumb = thumb_along(at, at.viewport[1] - 2.0 * PADDING, SHORTEST, 1, 0.0);
        self.thumb
            .set([PADDING, PADDING + thumb.offset, THUMB, thumb.length]);
        if at.max[1] <= 0.0 {
            self.opacity.snap(0.0);
        } else if before.is_some_and(|before| before.offset[1] != at.offset[1]) && !self.held.get()
        {
            self.opacity.pulse(1.0, 0.0, LINGER);
        }
    }

    fn dragged(&self, key: &str, event: &mut Drag, tx: &mut Tx) {
        tx.live_only();
        let Some(at) = self.at.get().filter(|at| at.max[1] > 0.0) else {
            return;
        };
        let track = at.viewport[1] - 2.0 * PADDING;
        let thumb = thumb_along(at, track, SHORTEST, 1, 0.0);
        let along = event.y - PADDING;
        match event.phase {
            Phase::Down if thumb.contains(along) => {
                event.data = along - thumb.offset;
                self.held.set(true);
                self.opacity.set(1.0);
            }
            Phase::Down => {
                let way = if along < thumb.offset { -PAGE } else { PAGE };
                let to = at.offset[1] + way * at.viewport[1];
                tx.scroll_to_y(key, to.clamp(0.0, at.max[1]));
            }
            Phase::Move if self.held.get() => {
                let to = offset_from_thumb(
                    at.viewport[1],
                    at.max[1],
                    at.offset[1],
                    track,
                    along - event.data,
                    SHORTEST,
                    0.0,
                );
                tx.scroll_to_y(key, to);
            }
            Phase::Move => {}
            Phase::Up => {
                if self.held.replace(false) {
                    self.opacity.pulse(1.0, 0.0, LINGER);
                }
            }
        }
    }
}

/// Lays the bar over `scroller`, which is keyed `key` and has `.scroll(…)`,
/// and any `scroll_fade_y`, already. Give the result the scroller's place in
/// the layout: `.grow(1.0)`, a height, and so on.
pub fn scroll_area(look: Look, key: &str, bar: &ScrollBar, face: BarLook, scroller: El) -> El {
    let theme = look.theme;
    let (rest, lit): (Color, Color) = match face {
        BarLook::Overlay => (pct(theme.foreground, 0.25), pct(theme.foreground, 0.4)),
        BarLook::Plain => (theme.border, theme.border),
    };
    let hover = look.motion.css_transition(secs::DEFAULT);
    let follow = bar.clone();
    let drag = bar.clone();
    let scrolled = key.to_owned();
    col()
        .min_h(0.0)
        .items_stretch()
        .child(
            scroller
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .chain_scroll_offset(move |at| follow.follow(at)),
        )
        .child(
            el().key("scroll-bar")
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(LANE)
                .live_opacity(
                    bar.opacity
                        .smooth_with(look.motion.css_ease(SHOW, TW))
                        .rest_with(look.motion.css_ease(HIDE, TW)),
                )
                .wheel_scrolls(key)
                .on_drag_any(move |event: &mut Drag, tx: &mut Tx| {
                    drag.dragged(&scrolled, event, tx)
                })
                .child(
                    el().live_rect(&bar.thumb)
                        .radius(THUMB / 2.0)
                        .fill(rest)
                        .hover_fill(lit)
                        .hover_motion(hover, hover),
                )
                .a11y_hidden(),
        )
}
