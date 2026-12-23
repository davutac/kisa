//! How the list scrolls: `rows::scroll`, with the pages read on the way. The list goes away while one
//! of its emails is in the form.

use super::feed;
use crate::ui::Ui;
use rune::{ScrollPos, Tx};

/// The list itself: it scrolls, and it has the keyboard for all its rows.
pub(super) const LIST: &str = "scheduled-list";

pub(super) fn moved(ui: &mut Ui, at: ScrollPos, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    let list = &state.list;
    let has_moved = state.scroll.moved(
        at,
        |scroll| (list.drawn(scroll.offset, scroll.viewport), scroll.fades()),
        tx,
    );
    if has_moved {
        feed::read_on(ui);
    }
}

pub(super) fn left(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().scheduled.scroll.left(tx);
}

pub(super) fn came(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    if std::mem::take(&mut state.was_editing) {
        tx.focus(LIST, false);
    }
    state.scroll.came(LIST, tx);
}
