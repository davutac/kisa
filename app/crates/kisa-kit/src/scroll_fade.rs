//! `scroll-fade-y` and `scroll-fade-x`: a scroller's edges fade out while
//! there is more to scroll toward them.
//!
//! The fade's width grows from nothing to its full size over the first 96
//! points of scrolling, eased, and shrinks the same way before the end.
//! `rune::ScrollFade` has no such mode, so the widths live in the app's state
//! and follow the scroll. That costs a view commit per scrolled frame within
//! 96 points of either end, and none between.

use crate::look::Look;
use rune::{Easing, El, ScrollPos, Tx};

const REVEAL: f32 = 96.0;

/// How far each edge of one scroller is revealed. Keep one per scroller.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeFades {
    start: f32,
    end: f32,
    viewport: f32,
}

impl EdgeFades {
    /// The two fades as drawn now, in points.
    pub fn widths(self, sizes: [FadeSize; 2]) -> [f32; 2] {
        [
            sizes[0].points(self.viewport) * self.start,
            sizes[1].points(self.viewport) * self.end,
        ]
    }
}

/// The full width of a fade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FadeSize {
    /// `min(12%, 40px)` of the viewport.
    Auto,
    Points(f32),
}

impl FadeSize {
    fn points(self, viewport: f32) -> f32 {
        match self {
            Self::Auto => (viewport * 0.12).min(40.0),
            Self::Points(points) => points,
        }
    }
}

/// CSS `ease-in-out` over the first 96 points.
fn reveal(hidden: f32) -> f32 {
    Easing::EASE_IN_OUT.eval((hidden / REVEAL).clamp(0.0, 1.0))
}

fn read(at: &ScrollPos, axis: usize) -> EdgeFades {
    EdgeFades {
        start: reveal(at.offset[axis]),
        end: reveal(at.max[axis] - at.offset[axis]),
        viewport: at.viewport[axis],
    }
}

fn follow<S: 'static>(
    scroller: El,
    axis: usize,
    state: impl Fn(&mut S) -> &mut EdgeFades + 'static,
) -> El {
    scroller.on_scroll_offset_state(move |s: &mut S, at: ScrollPos, tx: &mut Tx| {
        let next = read(&at, axis);
        let fades = state(s);
        if *fades == next {
            tx.live_only();
        } else {
            *fades = next;
        }
    })
}

/// Fades the top and bottom of `scroller`, which already has `.scroll(…)`.
/// `sizes` are the top's and the bottom's; `Points(0.0)` leaves one out.
/// With animations off there is no fade, as in the Electron app, where the
/// fades are scroll-driven animations.
pub fn scroll_fade_y<S: 'static>(
    look: Look,
    scroller: El,
    fades: EdgeFades,
    sizes: [FadeSize; 2],
    state: impl Fn(&mut S) -> &mut EdgeFades + 'static,
) -> El {
    if look.motion.off() {
        return scroller;
    }
    let [top, bottom] = fades.widths(sizes);
    follow(scroller, 1, state).clip_fade_linear(0.0, top, 0.0, bottom)
}

/// [`scroll_fade_y`] for a scroller with `.scroll_x()`.
pub fn scroll_fade_x<S: 'static>(
    look: Look,
    scroller: El,
    fades: EdgeFades,
    sizes: [FadeSize; 2],
    state: impl Fn(&mut S) -> &mut EdgeFades + 'static,
) -> El {
    if look.motion.off() {
        return scroller;
    }
    let [left, right] = fades.widths(sizes);
    follow(scroller, 0, state).clip_fade_linear(left, 0.0, right, 0.0)
}
