//! Where a list is scrolled to.
//!
//! A list goes away while something else takes its place, so its position is kept here and given back.
//! A change above what is being read moves the list by as much, so that nothing under the eye jumps.

use super::{Placed, Rows};
use kisa_kit::ui::scroll_area::ScrollBar;
use rune::{Easing, ScrollPos, Tx};

/// An edge fades in over this much hidden mail.
const FADE_REVEAL: f32 = 96.0;
const FADE_SHARE: f32 = 0.12;
const FADE_MOST: f32 = 40.0;
/// Steps closer together than this are a held key, and a smooth scroll would lag behind it.
const HELD: f64 = 0.15;

/// `list` is always the key of the element that scrolls, which also has the keyboard for its rows.
#[derive(Default)]
pub(crate) struct Scroll {
    pub offset: f32,
    pub viewport: f32,
    pub width: f32,
    most: f32,
    pub bar: ScrollBar,
    /// The list is not on screen, and what it reports as it comes back is not a wish.
    is_away: bool,
    /// When rows were last held in place.
    held_at: f64,
    /// When the keyboard last moved the current row.
    stepped_at: Option<f64>,
}

impl Scroll {
    /// How far the top and the bottom edge fade.
    pub fn fades(&self) -> [f32; 2] {
        let full = (self.viewport * FADE_SHARE).min(FADE_MOST);
        [self.offset, self.most - self.offset].map(|hidden| {
            let share = Easing::EASE_IN_OUT.eval((hidden / FADE_REVEAL).clamp(0.0, 1.0));
            (full * share).round()
        })
    }

    pub fn is_in_view(&self, row: &impl Placed) -> bool {
        let middle = row.top() + row.height() / 2.0;
        (self.offset..=self.offset + self.viewport).contains(&middle)
    }

    /// Whether the last row is drawn, which is eight rows before it comes into view.
    pub fn draws_last<R: Placed>(&self, rows: &Rows<R>) -> bool {
        self.viewport > 0.0 && rows.drawn(self.offset, self.viewport).end >= rows.rows().len()
    }

    /// The list says where it is. `seen` is what a frame draws of that: scrolling that leaves it as it
    /// is needs no new view. Returns whether anyone scrolled.
    pub fn moved<T: PartialEq>(
        &mut self,
        at: ScrollPos,
        seen: impl Fn(&Self) -> T,
        tx: &mut Tx,
    ) -> bool {
        if self.is_away {
            tx.live_only();
            return false;
        }
        let before = seen(self);
        self.offset = at.offset[1];
        [self.width, self.viewport] = at.viewport;
        self.most = at.max[1];
        if before == seen(self) {
            tx.live_only();
        }
        true
    }

    pub fn left(&mut self, tx: &mut Tx) {
        self.is_away = true;
        tx.live_only();
    }

    pub fn came(&mut self, list: &'static str, tx: &mut Tx) {
        self.is_away = false;
        if self.offset > 0.0 {
            tx.scroll_to_y(list, self.offset);
        }
        tx.live_only();
    }

    /// Moves there at once, and draws those rows with the same frame.
    pub fn jump(&mut self, list: &'static str, y: f32, tx: &mut Tx) {
        self.offset = y;
        tx.scroll_to_y(list, y);
    }

    /// Where a row is in the middle, or as near as the list's ends let it.
    fn centered(&self, row: &impl Placed) -> f32 {
        let y = row.top() + (row.height() - self.viewport) / 2.0;
        y.clamp(0.0, self.most.max(0.0))
    }

    /// Brings a row to the middle at once.
    pub fn center(&mut self, list: &'static str, row: &impl Placed, tx: &mut Tx) {
        self.jump(list, self.centered(row), tx);
    }

    /// The keyboard moved to this row, which glides to the middle unless the key is held.
    pub fn step_to(&mut self, list: &'static str, row: &impl Placed, tx: &mut Tx) {
        let now = tx.clock();
        let before = self.stepped_at.replace(now);
        if before.is_some_and(|before| now - before < HELD) {
            self.center(list, row, tx);
        } else {
            tx.scroll_to(list, 0.0, self.centered(row));
        }
        tx.focus(list, false);
    }

    /// Scrolls no further than it takes to see a row.
    pub fn show(&mut self, list: &'static str, row: &impl Placed, tx: &mut Tx) {
        if row.top() < self.offset {
            self.jump(list, row.top(), tx);
        } else if row.end() > self.offset + self.viewport {
            self.jump(list, row.end() - self.viewport, tx);
        }
    }

    /// Keeps the first row in view where it is after rows came or went above it. Everything then stands
    /// where it did, so nothing may glide there.
    pub fn hold<R: Placed>(
        &mut self,
        list: &'static str,
        before: &Rows<R>,
        rows: &Rows<R>,
        tx: &mut Tx,
    ) {
        if self.offset <= 0.0 {
            return;
        }
        let anchor = before.rows().get(before.first_below(self.offset));
        let moved = anchor.and_then(|row| Some(rows.get(row.key())?.top() - row.top()));
        let now = tx.clock();
        if let Some(by) = moved.filter(|by| *by != 0.0) {
            self.jump(list, (self.offset + by).max(0.0), tx);
            self.held_at = now;
            tx.instant();
        } else if self.held_at.to_bits() == now.to_bits() {
            // The answer came before that was drawn, and its own change would set the rows gliding.
            tx.instant();
        }
    }
}
