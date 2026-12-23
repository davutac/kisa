//! How the mailbox scrolls: `rows::scroll`, with the days' headings and the pages read on the way.

use super::feed;
use super::list::{self, List};
use crate::rows::scroll::Scroll;
use crate::search;
use crate::ui::Ui;
use rune::{ScrollPos, Tx};

/// The list itself: it scrolls, and it has the keyboard for all its rows.
pub(crate) const LIST: &str = "mailbox-list";

/// What a frame draws of the position.
#[derive(PartialEq)]
struct Seen {
    rows: std::ops::Range<usize>,
    pinned: Option<(usize, f32)>,
    fades: [f32; 2],
}

impl Seen {
    fn of(scroll: &Scroll, list: &List) -> Self {
        let day = |at: usize| list.rows()[..=at].iter().rposition(|row| row.opens_day);
        Self {
            rows: list.drawn(scroll.offset, scroll.viewport),
            pinned: list::pinned(list, scroll.offset)
                .map(|(at, pushed)| (day(at).unwrap_or(0), pushed)),
            fades: fades(scroll, list),
        }
    }
}

/// How far the top and the bottom edge fade. A pinned heading marks the top edge itself.
pub(super) fn fades(scroll: &Scroll, list: &List) -> [f32; 2] {
    let [top, bottom] = scroll.fades();
    [if list::is_grouped(list) { 0.0 } else { top }, bottom]
}

pub(super) fn moved(ui: &mut Ui, at: ScrollPos, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    let list = &state.list;
    if state.scroll.moved(at, |scroll| Seen::of(scroll, list), tx) {
        read_on(ui);
    }
}

/// Reads the next page once the last row is drawn.
pub(super) fn read_on(ui: &mut Ui) {
    let state = &ui.main().mailbox;
    if state.scroll.draws_last(&state.list)
        && !search::shows_results(ui)
        && state.feed.has_more()
        && state.feed.failure().is_none()
    {
        feed::read_next(ui);
    }
}

pub(super) fn left(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().mailbox.scroll.left(tx);
}

pub(super) fn came(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().mailbox.scroll.came(LIST, tx);
}
