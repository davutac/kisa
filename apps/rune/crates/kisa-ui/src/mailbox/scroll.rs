//! Where the list is scrolled to.
//!
//! The list goes away while a conversation or another page takes its place, so its position is kept
//! here and given back. A change above what is being read moves the list by as much, so that nothing
//! under the eye jumps.

use super::feed;
use super::list::{List, Row};
use crate::search;
use crate::ui::Ui;
use kisa_kit::ui::scroll_area::ScrollBar;
use rune::{Easing, ScrollPos, Tx};

/// The list itself: it scrolls, and it has the keyboard for all its rows.
pub(crate) const LIST: &str = "mailbox-list";

/// The bottom edge fades in over this much hidden mail.
const FADE_REVEAL: f32 = 96.0;
const FADE_SHARE: f32 = 0.12;
const FADE_MOST: f32 = 40.0;

#[derive(Default)]
pub(crate) struct Scroll {
    pub offset: f32,
    pub viewport: f32,
    most: f32,
    pub bar: ScrollBar,
    /// The list is not on screen, and what it reports as it comes back is not a wish.
    is_away: bool,
    /// When rows were last held in place.
    held_at: f64,
}

/// What a frame draws of the position. Scrolling that leaves it as it is needs no new view.
#[derive(PartialEq)]
struct Seen {
    rows: std::ops::Range<usize>,
    pinned: Option<(usize, f32)>,
    fades: [f32; 2],
}

impl Scroll {
    /// How far the top and the bottom edge fade. A pinned heading marks the top edge itself.
    pub fn fades(&self, list: &List) -> [f32; 2] {
        let full = (self.viewport * FADE_SHARE).min(FADE_MOST);
        let width = |hidden: f32| {
            (full * Easing::EASE_IN_OUT.eval((hidden / FADE_REVEAL).clamp(0.0, 1.0))).round()
        };
        let top = if list.is_grouped() {
            0.0
        } else {
            width(self.offset)
        };
        [top, width(self.most - self.offset)]
    }

    /// The day whose heading is pinned, by its first row in view, and how far up it is pushed.
    pub fn pinned(&self, list: &List) -> Option<(usize, f32)> {
        list.pinned(self.offset.max(0.0))
    }

    fn seen(&self, list: &List) -> Seen {
        let day = |at: usize| list.rows()[..=at].iter().rposition(|row| row.opens_day);
        Seen {
            rows: list.drawn(self.offset, self.viewport),
            pinned: self
                .pinned(list)
                .map(|(at, pushed)| (day(at).unwrap_or(0), pushed)),
            fades: self.fades(list),
        }
    }

    pub fn is_in_view(&self, row: &Row) -> bool {
        let middle = row.top + row.height / 2.0;
        (self.offset..=self.offset + self.viewport).contains(&middle)
    }
}

pub(super) fn moved(ui: &mut Ui, at: ScrollPos, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    let (list, scroll) = (&state.list, &mut state.scroll);
    if scroll.is_away {
        tx.live_only();
        return;
    }
    let before = scroll.seen(list);
    scroll.offset = at.offset[1];
    scroll.viewport = at.viewport[1];
    scroll.most = at.max[1];
    let is_same = before == scroll.seen(list);
    if is_same {
        tx.live_only();
    }
    read_on(ui);
}

/// Reads the next page once the last row is drawn, which is eight rows before it comes into view.
pub(super) fn read_on(ui: &mut Ui) {
    let state = &ui.main().mailbox;
    let scroll = &state.scroll;
    if scroll.viewport <= 0.0
        || search::shows_results(ui)
        || !state.feed.has_more()
        || state.feed.failure().is_some()
    {
        return;
    }
    let count = state.list.rows().len();
    if state.list.drawn(scroll.offset, scroll.viewport).end >= count {
        feed::read_next(ui);
    }
}

pub(super) fn left(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().mailbox.scroll.is_away = true;
    tx.live_only();
}

pub(super) fn came(ui: &mut Ui, tx: &mut Tx) {
    let scroll = &mut ui.main_mut().mailbox.scroll;
    scroll.is_away = false;
    if scroll.offset > 0.0 {
        tx.scroll_to_y(LIST, scroll.offset);
    }
    tx.live_only();
}

/// Moves there at once, and draws those rows with the same frame.
pub(super) fn jump(ui: &mut Ui, y: f32, tx: &mut Tx) {
    ui.main_mut().mailbox.scroll.offset = y;
    tx.scroll_to_y(LIST, y);
}

/// Brings a row to the middle, or as near as the list's ends let it.
pub(super) fn center(ui: &mut Ui, at: usize, is_smooth: bool, tx: &mut Tx) {
    let state = &ui.main().mailbox;
    let Some(row) = state.list.rows().get(at) else {
        return;
    };
    let scroll = &state.scroll;
    let y = (row.top + (row.height - scroll.viewport) / 2.0).clamp(0.0, scroll.most.max(0.0));
    if is_smooth {
        tx.scroll_to(LIST, 0.0, y);
    } else {
        jump(ui, y, tx);
    }
}

/// Scrolls no further than it takes to see a row.
pub(super) fn show(ui: &mut Ui, at: usize, tx: &mut Tx) {
    let state = &ui.main().mailbox;
    let Some(row) = state.list.rows().get(at) else {
        return;
    };
    let (offset, viewport) = (state.scroll.offset, state.scroll.viewport);
    let y = if row.top < offset {
        row.top
    } else if row.end() > offset + viewport {
        row.end() - viewport
    } else {
        return;
    };
    jump(ui, y, tx);
}

/// Keeps the first row in view where it is after rows came or went above it. Everything then stands
/// where it did, so nothing may glide there.
pub(super) fn hold(ui: &mut Ui, before: &List, tx: &mut Tx) {
    let state = &ui.main().mailbox;
    let offset = state.scroll.offset;
    if offset <= 0.0 {
        return;
    }
    let anchor = before.rows().get(before.first_below(offset));
    let moved = anchor.and_then(|row| Some(state.list.get(&row.key)?.top - row.top));
    let now = tx.clock();
    if let Some(by) = moved.filter(|by| *by != 0.0) {
        jump(ui, (offset + by).max(0.0), tx);
        ui.main_mut().mailbox.scroll.held_at = now;
        tx.instant();
    } else if state.scroll.held_at.to_bits() == now.to_bits() {
        // The answer came before that was drawn, and its own change would set the rows gliding.
        tx.instant();
    }
}
