//! The current row and the ticked ones.
//!
//! The current row is where the keyboard is, and what a key acts on while nothing is ticked. Ticking
//! rows takes over: then keys and the bar act on all of those.

use super::bar::BAR;
use super::list::List;
use super::scroll::{self, LIST};
use super::view::BELOW_BAR;
use super::{Where, open};
use crate::nav::Direction;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{MAX_BULK_THREADS, ThreadKey, ThreadSummary};
use rune::{Drag, LiveRegion, Phase, Tx};
use std::collections::HashSet;
use std::rc::Rc;

/// Moves closer together than this are a held key, and a smooth scroll would lag behind it.
const HELD: f64 = 0.15;
/// How far a press may stray and still be a click.
pub(super) const SLOP: f32 = 15.0;
/// How near the list's edge a drag scrolls it, how fast, and how far outside it still does.
const EDGE: f32 = 64.0;
const SPEED: f32 = 18.0;
const OVERSHOOT: f32 = 32.0;

/// A drag that ticks the rows it passes over, or unticks them if the first one was ticked.
pub(crate) struct Painting {
    anchor: ThreadKey,
    ticks: bool,
    initial: Vec<ThreadKey>,
    last: ThreadKey,
}

impl Painting {
    /// The row that has the pointer, which has to stay however far the list scrolls.
    pub fn anchor(&self) -> &ThreadKey {
        &self.anchor
    }
}

// ---------------------------------------------------------------- Reading

pub(super) fn current(ui: &Ui) -> Option<Rc<ThreadSummary>> {
    let state = &ui.main().mailbox;
    let row = state.list.get(state.selected.as_ref()?)?;
    Some(Rc::clone(&row.thread))
}

/// The ticked conversations as they show.
pub(super) fn checked(ui: &Ui) -> Vec<Rc<ThreadSummary>> {
    let state = &ui.main().mailbox;
    state
        .checked
        .iter()
        .filter_map(|key| state.list.get(key))
        .map(|row| Rc::clone(&row.thread))
        .collect()
}

fn announce(count: usize, tx: &mut Tx) {
    let text = match count {
        0 => "Selection cleared".to_owned(),
        1 => "1 conversation selected".to_owned(),
        count => format!("{count} conversations selected"),
    };
    tx.announce(text, LiveRegion::Polite);
}

// ---------------------------------------------------------------- Changing

/// A click on a row, or its default action. With rows ticked a click ticks this one too; the keyboard
/// opens nothing until the selection is cleared.
pub(super) fn activate(ui: &mut Ui, key: &ThreadKey, tx: &mut Tx) {
    if ui.main().mailbox.checked.is_empty() {
        open(ui, key.clone(), Where::Preferred, tx);
    } else if tx.press_point().is_some() {
        toggle(ui, key);
    }
}

/// Ticks or unticks a row, which becomes the current one.
pub(super) fn toggle(ui: &mut Ui, key: &ThreadKey) {
    let state = &mut ui.main_mut().mailbox;
    match state.checked.iter().position(|other| other == key) {
        Some(at) => {
            state.checked.remove(at);
        }
        None => state.checked.push(key.clone()),
    }
    set_current(ui, key.clone());
}

pub(super) fn set_current(ui: &mut Ui, key: ThreadKey) {
    let state = &mut ui.main_mut().mailbox;
    if state.selected.as_ref() != Some(&key) {
        state.selected = Some(key);
    }
}

pub(super) fn step(ui: &mut Ui, direction: Direction, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    let rows = state.list.rows();
    let Some(last) = rows.len().checked_sub(1) else {
        return;
    };
    let current = state
        .selected
        .as_ref()
        .and_then(|key| state.list.position(key));
    let in_view = |at: &usize| state.scroll.is_in_view(&rows[*at]);
    let first = state.list.first_below(state.scroll.offset);
    let drawn = first
        ..state
            .list
            .drawn(state.scroll.offset, state.scroll.viewport)
            .end;
    let at = match (current, direction) {
        (Some(at), Direction::Forward) => (at + 1).min(last),
        (Some(at), Direction::Back) => at.saturating_sub(1),
        (None, Direction::Forward) => drawn.into_iter().find(in_view).unwrap_or(0),
        (None, Direction::Back) => drawn.into_iter().rev().find(in_view).unwrap_or(last),
    };
    let key = rows[at].key.clone();
    let now = tx.clock();
    let is_held = state
        .moved_at
        .replace(now)
        .is_some_and(|before| now - before < HELD);
    set_current(ui, key);
    scroll::center(ui, at, !is_held, tx);
    tx.focus(LIST, false);
}

pub(super) fn select_all(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    let count = state.list.rows().len();
    if count > MAX_BULK_THREADS {
        let limit = "Select up to 5,000 conversations. Narrow the selection first.";
        ui.show_error(MAIN, limit, tx);
        return;
    }
    if state.checked.len() < count {
        state.checked = state
            .list
            .rows()
            .iter()
            .map(|row| row.key.clone())
            .collect();
        announce(count, tx);
    }
}

/// Unticks everything.
pub(super) fn uncheck(ui: &mut Ui, tx: &mut Tx) {
    if !std::mem::take(&mut ui.main_mut().mailbox.checked).is_empty() {
        leave_bar(tx);
        announce(0, tx);
    }
}

/// The bar goes with the last tick. The keyboard goes from its buttons to the list, or it would land
/// on whatever is nearest.
fn leave_bar(tx: &mut Tx) {
    if tx.focus_within(BAR) {
        tx.focus(LIST, false);
    }
}

/// Unticks everything and leaves no row current.
pub(super) fn clear(ui: &mut Ui, tx: &mut Tx) {
    uncheck(ui, tx);
    let state = &mut ui.main_mut().mailbox;
    state.selected = None;
}

/// Rows came, went or moved. The current row that left gives way to the next one still there, else to
/// the one before, and what is no longer listed is not ticked.
pub(super) fn follow(ui: &mut Ui, before: &List, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    let list = &state.list;
    let had_ticks = !state.checked.is_empty();
    state.checked.retain(|key| list.position(key).is_some());
    if had_ticks && state.checked.is_empty() {
        leave_bar(tx);
    }
    let left = state.hovered.take_if(|key| list.position(key).is_none());
    if left.is_some_and(|key| is_focus_on(&key, tx)) {
        tx.focus(LIST, false);
    }
    let Some(selected) = &state.selected else {
        return;
    };
    if list.position(selected).is_some() {
        return;
    }
    // Opened from elsewhere, it was never a row here.
    let Some(at) = before.position(selected) else {
        return;
    };
    if is_focus_on(selected, tx) {
        tx.focus(LIST, false);
    }
    let (above, below) = before.rows().split_at(at);
    let is_listed = |key: &&ThreadKey| list.position(key).is_some();
    let next = below.iter().map(|row| &row.key).find(is_listed);
    let previous = || above.iter().rev().map(|row| &row.key).find(is_listed);
    state.selected = next.or_else(previous).cloned();
}

/// Whether a button in this row has the keyboard.
fn is_focus_on(key: &ThreadKey, tx: &Tx) -> bool {
    tx.focus_within(&super::row_key(key))
}

// ---------------------------------------------------------------- Painting

/// The pointer is held on a row. `y` is where it is in the list. A checkbox ticks at once, a row only
/// after the pointer has moved enough not to be a click.
pub(super) fn drag(
    ui: &mut Ui,
    key: &ThreadKey,
    y: f32,
    is_checkbox: bool,
    event: &Drag,
    tx: &mut Tx,
) {
    match event.phase {
        Phase::Down if is_checkbox => start(ui, key),
        Phase::Down => tx.live_only(),
        Phase::Move => {
            let has_moved = event.dx.abs() > SLOP || event.dy.abs() > SLOP;
            if ui.main().mailbox.painting.is_none() {
                if !has_moved || is_checkbox {
                    tx.live_only();
                    return;
                }
                start(ui, key);
            }
            paint(ui, y, tx);
        }
        Phase::Up => finish(ui, tx),
    }
}

fn start(ui: &mut Ui, key: &ThreadKey) {
    let state = &mut ui.main_mut().mailbox;
    let initial = state.checked.clone();
    let ticks = !initial.contains(key);
    state.painting = Some(Painting {
        anchor: key.clone(),
        ticks,
        initial,
        last: key.clone(),
    });
    cover(ui, key.clone());
}

/// Gives the rows from the first to this one what the first got, and the others back what they had.
fn cover(ui: &mut Ui, to: ThreadKey) {
    let state = &mut ui.main_mut().mailbox;
    let Some(painting) = &mut state.painting else {
        return;
    };
    let list = &state.list;
    let (Some(one), Some(other)) = (list.position(&painting.anchor), list.position(&to)) else {
        return;
    };
    let rows = &list.rows()[one.min(other)..=one.max(other)];
    let painted: HashSet<&ThreadKey> = rows.iter().map(|row| &row.key).collect();
    let mut checked: Vec<ThreadKey> = painting
        .initial
        .iter()
        .filter(|key| !painted.contains(key))
        .cloned()
        .collect();
    if painting.ticks {
        checked.extend(rows.iter().map(|row| row.key.clone()));
    }
    checked.sort_by_key(|key| list.position(key));
    painting.last = to.clone();
    state.checked = checked;
    set_current(ui, to);
}

fn paint(ui: &mut Ui, y: f32, tx: &mut Tx) {
    let state = &ui.main().mailbox;
    let scroll = &state.scroll;
    let (top, bottom) = (scroll.offset, scroll.offset + scroll.viewport);
    let at = state.list.first_below(y.clamp(top, bottom - 1.0));
    let under = state.list.rows().get(at).map(|row| row.key.clone());

    // Still scrolls while the pointer is a little outside.
    let speed = if y < top - OVERSHOOT || y > bottom + OVERSHOOT {
        0.0
    } else if y < top + EDGE {
        -SPEED * ((top + EDGE - y) / EDGE).min(1.0)
    } else if y > bottom - EDGE {
        SPEED * ((y - bottom + EDGE) / EDGE).min(1.0)
    } else {
        0.0
    };
    let most = (state.list.height() + BELOW_BAR - scroll.viewport).max(0.0);
    let to = (top + speed).clamp(0.0, most);
    if speed != 0.0 {
        if (to - top).abs() > f32::EPSILON {
            tx.scroll_to_y(LIST, to);
        }
        tx.drag_repeat_next_frame();
    }
    let is_new = state
        .painting
        .as_ref()
        .is_some_and(|painting| under.as_ref() != Some(&painting.last));
    match under {
        Some(key) if is_new => cover(ui, key),
        _ => tx.live_only(),
    }
}

fn finish(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    let Some(painting) = state.painting.take() else {
        tx.live_only();
        return;
    };
    let before: HashSet<&ThreadKey> = painting.initial.iter().collect();
    let after: HashSet<&ThreadKey> = state.checked.iter().collect();
    if before != after {
        announce(state.checked.len(), tx);
    }
    tx.focus(LIST, false);
}
