//! Where the list is scrolled to. The list goes away while one of its emails is in the form, so its
//! position is kept here and given back. A change above what is being read moves the list by as much.

use super::feed;
use super::list::{List, Row};
use crate::ui::Ui;
use kisa_kit::ui::scroll_area::ScrollBar;
use rune::{Easing, ScrollPos, Tx};

/// The list itself: it scrolls, and it has the keyboard for all its rows.
pub(super) const LIST: &str = "scheduled-list";

/// An edge fades in over this much hidden mail.
const FADE_REVEAL: f32 = 96.0;
const FADE_SHARE: f32 = 0.12;
const FADE_MOST: f32 = 40.0;

#[derive(Default)]
pub(super) struct Scroll {
    pub offset: f32,
    pub viewport: f32,
    most: f32,
    pub bar: ScrollBar,
    /// The list is not on screen, and what it reports as it comes back is not a wish.
    is_away: bool,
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

    pub fn is_in_view(&self, row: &Row) -> bool {
        let middle = row.top + row.height / 2.0;
        (self.offset..=self.offset + self.viewport).contains(&middle)
    }
}

pub(super) fn moved(ui: &mut Ui, at: ScrollPos, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    let (list, scroll) = (&state.list, &mut state.scroll);
    if scroll.is_away {
        tx.live_only();
        return;
    }
    let before = (list.drawn(scroll), scroll.fades());
    scroll.offset = at.offset[1];
    scroll.viewport = at.viewport[1];
    scroll.most = at.max[1];
    if before == (list.drawn(scroll), scroll.fades()) {
        tx.live_only();
    }
    feed::read_on(ui);
}

pub(super) fn left(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().scheduled.scroll.is_away = true;
    tx.live_only();
}

pub(super) fn came(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    if std::mem::take(&mut state.was_editing) {
        tx.focus(LIST, false);
    }
    let scroll = &mut state.scroll;
    scroll.is_away = false;
    if scroll.offset > 0.0 {
        tx.scroll_to_y(LIST, scroll.offset);
    }
    tx.live_only();
}

/// Moves there at once, and draws those rows with the same frame.
pub(super) fn jump(ui: &mut Ui, y: f32, tx: &mut Tx) {
    ui.main_mut().scheduled.scroll.offset = y;
    tx.scroll_to_y(LIST, y);
}

/// Brings a row to the middle, or as near as the list's ends let it.
pub(super) fn center(ui: &mut Ui, at: usize, is_smooth: bool, tx: &mut Tx) {
    let state = &ui.main().scheduled;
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

/// Keeps the first row in view where it is after rows came or went above it. Everything then stands
/// where it did, so nothing may glide there.
pub(super) fn hold(ui: &mut Ui, before: &List, tx: &mut Tx) {
    let state = &ui.main().scheduled;
    let offset = state.scroll.offset;
    if offset <= 0.0 {
        return;
    }
    let anchor = before.rows().get(before.first_below(offset));
    let moved = anchor.and_then(|row| Some(state.list.get(&row.item.key)?.top - row.top));
    if let Some(by) = moved.filter(|by| *by != 0.0) {
        jump(ui, (offset + by).max(0.0), tx);
        tx.instant();
    }
}
