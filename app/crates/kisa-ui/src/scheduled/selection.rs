//! Which row is current. The list has the keyboard for all its rows, and its current row's buttons
//! are reached with the arrows to either side.

use super::list::List;
use super::row::row_key;
use super::scroll::LIST;
use crate::nav::Direction;
use crate::ui::Ui;
use kisa_contracts::{ScheduledKey, ScheduledSummary};
use rune::{Key, KeyEvent, Tx};

pub(super) const CANCEL: &str = "cancel";
pub(super) const DISCARD: &str = "discard";

pub(super) fn current(ui: &Ui) -> Option<&ScheduledSummary> {
    let state = &ui.main().scheduled;
    let row = state.list.get(state.selected.as_ref()?)?;
    Some(&row.item)
}

pub(super) fn step(ui: &mut Ui, direction: Direction, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    let current = state.selected.as_ref();
    let Some(at) = state.list.step(&state.scroll, current, direction) else {
        return;
    };
    let row = &state.list.rows()[at];
    state.selected = Some(row.item.key.clone());
    state.scroll.step_to(LIST, row, tx);
}

/// Nothing is current, and a row under the pointer hides its buttons until the pointer comes again.
pub(super) fn clear(ui: &mut Ui) {
    let state = &mut ui.main_mut().scheduled;
    state.selected = None;
    state.hovered = None;
}

/// After the rows changed: a current row that is gone gives way to the one that took its place. Its
/// buttons cannot keep the keyboard, so the list takes it.
pub(super) fn follow(ui: &mut Ui, before: &List, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    let is_there = |key: &ScheduledKey| state.list.get(key).is_some();
    if state.hovered.as_ref().is_some_and(|key| !is_there(key)) {
        state.hovered = None;
    }
    let Some(gone) = state.selected.clone().filter(|key| !is_there(key)) else {
        return;
    };
    state.selected = state.list.successor(before, &gone).cloned();
    if tx.focus_within(&row_key(&gone)) {
        tx.focus(LIST, false);
    }
}

/// The arrows to either side go from the row to its buttons and back.
pub(super) fn walk(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let way = match event.key {
        Key::Right => 1,
        Key::Left => -1,
        _ => return false,
    };
    if event.is_command_chord() {
        return false;
    }
    let Some(item) = current(ui) else {
        return false;
    };
    let row = row_key(&item.key);
    let stops = [
        LIST.to_owned(),
        format!("{row}-{CANCEL}"),
        format!("{row}-{DISCARD}"),
    ];
    let at = stops
        .iter()
        .skip(1)
        .position(|key| tx.focus_within(key))
        .map_or(0, |at| at as isize + 1);
    if let Some(stop) = usize::try_from(at + way).ok().and_then(|at| stops.get(at)) {
        tx.focus(stop.as_str(), true);
    }
    true
}
