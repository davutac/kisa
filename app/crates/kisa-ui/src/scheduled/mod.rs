//! The Scheduled page: mail that is sent later, and mail that waits for the user. How many there are,
//! for the sidebar, is `data::scheduled`.
//!
//! - [`feed`]: the emails of the accounts in scope, read a page at a time
//! - [`list`]: the rows, in their order, with where each stands
//! - [`scroll`], [`selection`]: where the list is, and which row is current
//! - [`actions`]: opening, canceling and discarding one from the list
//! - [`view`](mod@view), [`row`] draw it
//!
//! An email is named by its [`ScheduledKey`], which holds its account. Every change to what the list holds ends in [`refresh`].

mod actions;
mod feed;
mod list;
mod notice;
pub(crate) mod quiet;
mod row;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod scroll;
mod selection;
#[cfg(all(test, feature = "scenes"))]
mod tests;
mod view;

use crate::compose;
use crate::hotkeys::Command;
use crate::nav::{self, Direction, Page};
use crate::rows::scroll::Scroll;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{ScheduledChangeKind, ScheduledKey};
use kisa_kit::collapse::Widths;
use rune::Tx;
use scroll::LIST;

pub use view::{titlebar, view};

#[derive(Default)]
pub struct State {
    /// An email to open as soon as the page has loaded, from its notification.
    pub(crate) requested: Option<ScheduledKey>,
    feed: feed::Feed,
    list: list::List,
    /// Counts the lists shown. Rows glide within one list, never from one to another.
    generation: u64,
    scroll: Scroll,
    /// The row the keyboard is on.
    selected: Option<ScheduledKey>,
    hovered: Option<ScheduledKey>,
    /// How far the rows on screen are drawn back from their buttons.
    rooms: Widths,
    /// The email the service was asked to open. One at a time.
    opening: Option<ScheduledKey>,
    /// The form has taken the list's place, and the keyboard goes back to the list with it.
    was_editing: bool,
}

/// Whether the page shows one email in the composer instead of the list.
pub fn is_editing(ui: &Ui) -> bool {
    compose::scheduled_item(ui).is_some()
}

/// Opens this email once the page is there. The caller goes to the page.
pub(crate) fn request_open(ui: &mut Ui, key: ScheduledKey) {
    ui.main_mut().scheduled.requested = Some(key);
    if nav::page(ui) == Page::Scheduled {
        ui.after(MAIN, std::time::Duration::ZERO, open_requested);
    }
}

/// The page is on screen: reads the list of the accounts in scope, then opens `State::requested`.
pub(crate) fn opened(ui: &mut Ui, tx: &mut Tx) {
    start_over(ui, tx);
}

/// The page has gone. The emails read stay, so that it opens with them the next time.
pub(crate) fn closed(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    state.requested = None;
    state.opening = None;
    state.was_editing = false;
    // One that was being edited has been dealt with by `compose::prepare_to_leave`.
    compose::closed(ui, tx);
}

/// The scope is another one: reads its list if the page is open.
pub(crate) fn scope_changed(ui: &mut Ui, tx: &mut Tx) {
    if nav::page(ui) == Page::Scheduled {
        start_over(ui, tx);
    }
}

/// Accounts were connected or disconnected: drops cached lists and reads the one in view anew.
pub(crate) fn accounts_changed(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().scheduled.feed.forget_all();
    if nav::page(ui) == Page::Scheduled {
        feed::show(ui);
        refresh(ui, tx);
    }
}

/// One was added, changed, sent or removed: reads the list again if it may hold it. One that is
/// gone while its form is open takes the form with it, since there is nothing left to save to.
pub(crate) fn mail_changed(
    ui: &mut Ui,
    key: &ScheduledKey,
    kind: ScheduledChangeKind,
    tx: &mut Tx,
) {
    if kind == ScheduledChangeKind::Remove && compose::scheduled_item(ui) == Some(key) {
        compose::closed(ui, tx);
    }
    feed::changed(ui, &key.account_id, nav::page(ui) == Page::Scheduled);
}

/// Shows a list from its top, with nothing selected.
fn start_over(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    state.selected = None;
    state.hovered = None;
    state.generation += 1;
    state.list = list::List::default();
    feed::show(ui);
    ui.main_mut().scheduled.scroll.jump(LIST, 0.0, tx);
    refresh(ui, tx);
}

/// Works out the rows anew after what the list holds has changed, and keeps the selection and the
/// position true to them. A change that did not start from this window's input says `tx.animated()`
/// first.
fn refresh(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().scheduled;
    let list = list::of(state.feed.items());
    let before = std::mem::replace(&mut state.list, list);
    selection::follow(ui, &before, tx);
    let state = &mut ui.main_mut().scheduled;
    state.scroll.hold(LIST, &before, &state.list, tx);
    feed::read_on(ui);
    open_requested(ui, tx);
}

/// Opens the email its notification asked for, once the list has it. It may be some pages down.
fn open_requested(ui: &mut Ui, tx: &mut Tx) {
    let state = &ui.main().scheduled;
    let Some(key) = &state.requested else {
        return;
    };
    if state.feed.is_loading() || state.feed.failure().is_some() {
        return;
    }
    let is_there = state.list.get(key).is_some();
    if !is_there && state.feed.has_more() {
        feed::read_next(ui);
        return;
    }
    let Some(key) = ui.main_mut().scheduled.requested.take() else {
        return;
    };
    if is_there {
        actions::open(ui, key, tx);
    } else {
        let message = "That scheduled email is no longer available";
        ui.show_error(MAIN, message, tx);
    }
}

/// The `Scheduled…` commands.
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    let state = &ui.main().scheduled;
    if is_editing(ui) {
        return false;
    }
    match command {
        Command::ScheduledNext | Command::ScheduledPrevious => !state.list.is_empty(),
        Command::ScheduledOpen | Command::ScheduledCancel | Command::ScheduledDiscard => {
            selection::current(ui).is_some_and(actions::can_act)
        }
        Command::ScheduledReload => !state.feed.is_loading() && !state.feed.is_reading_next(),
        Command::ScheduledClearActiveRow => true,
        _ => false,
    }
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    let selected = ui.main().scheduled.selected.clone();
    match (command, selected) {
        (Command::ScheduledNext, _) => selection::step(ui, Direction::Forward, tx),
        (Command::ScheduledPrevious, _) => selection::step(ui, Direction::Back, tx),
        (Command::ScheduledClearActiveRow, _) => selection::clear(ui),
        (Command::ScheduledReload, _) => feed::reload(ui),
        (Command::ScheduledOpen, Some(key)) => actions::open(ui, key, tx),
        (Command::ScheduledCancel, Some(key)) => actions::cancel(ui, key),
        (Command::ScheduledDiscard, Some(key)) => actions::ask_to_discard(ui, key),
        _ => {}
    }
}
