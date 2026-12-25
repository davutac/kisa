//! The list of conversations: rows, selection, the bar for a selection, and what is done to mail.
//!
//! - [`actions`]: every change to mail, whoever asks for it
//! - [`availability`]: what a conversation's place allows
//! - [`feed`]: the mailbox's conversations, read from the cache a page at a time
//! - [`list`]: the rows on screen, worked out from the feed or the search's results
//! - [`scroll`], [`selection`]: where the list is, and what of it is chosen
//! - [`commands`]: the keyboard's side of it
//! - [`view`](mod@view), [`row`], [`bar`] and the rest draw it
//!
//! It owns which conversation is opened next. `reader` shows one and closes it; opening the one before
//! or after goes through [`move_conversation`], because only the list knows its neighbours.
//!
//! Every change to what the list holds ends in [`refresh`], which works out the rows and keeps the
//! selection and the position true to them.

pub mod actions;
mod attachments;
pub mod availability;
mod bar;
mod commands;
mod copy_code;
mod feed;
mod labels;
mod list;
mod placeholder;
pub(crate) mod plans;
mod quick_actions;
mod row;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod scroll;
mod selection;
mod sender;
#[cfg(test)]
mod tests;
mod view;

use crate::nav::Direction;
use crate::reader::ahead;
use crate::rows::scroll::Scroll;
use crate::ui::Ui;
use crate::windows::MAIN;
use crate::{reader, search};
use kisa_contracts::{ThreadKey, ThreadListChange, ThreadSummary};
use kisa_kit::collapse::Widths;
use kisa_kit::ui::menu::MenuState;
use rune::Tx;
use std::rc::Rc;
use std::time::Duration;

pub(crate) use commands::{enabled, run};
pub(crate) use feed::{ensure_labels, latest};
pub(crate) use list::shown;
pub(crate) use placeholder::{Placeholder, Trailing};
pub(crate) use scroll::LIST;
pub(crate) use sender::{account_chip, unread_dot};
pub(crate) use view::{Shows, list_view};
pub use view::{titlebar, view};

#[derive(Default)]
pub struct State {
    /// The row the keyboard is on.
    pub selected: Option<ThreadKey>,
    /// The rows ticked for an action on all of them.
    pub checked: Vec<ThreadKey>,
    feed: feed::Feed,
    list: list::List,
    /// Counts the lists shown. Rows glide within one list, never from one to another.
    generation: u64,
    scroll: Scroll,
    hovered: Option<ThreadKey>,
    /// How far the rows on screen are drawn back from their actions.
    rooms: Widths,
    /// The room of the unread dots of those rows.
    dots: Widths,
    /// The last row of this list went while it was on screen.
    is_emptied: bool,
    painting: Option<selection::Painting>,
    neighbors: Option<Neighbors>,
    label_menu: MenuState,
    copied: copy_code::Copied,
    opening: Option<attachments::Opening>,
    /// The minutes are being counted, for headings that a new day changes.
    has_clock: bool,
}

/// The conversations around the open one, as the list last had it. Opening one can take it off an
/// unread-only list, and the way on must not go with it.
struct Neighbors {
    from: ThreadKey,
    next: Option<ThreadKey>,
    previous: Option<ThreadKey>,
}

impl State {
    /// How wide the list is, as last laid out.
    pub(crate) fn width(&self) -> f32 {
        self.scroll.width
    }
}

/// The column the list and an open conversation stand in, as `shell` keys it.
const CONTENT: &str = "content";

/// Names a row on screen. Two accounts can have a conversation of the same id.
pub(crate) fn row_key(key: &ThreadKey) -> String {
    format!("thread-{}-{}", key.account_id, key.thread_id)
}

/// How to open a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// As the setting "open conversations in new windows" says: a click or Enter on a row.
    Preferred,
    /// Over the list.
    Inline,
    /// In a window of its own.
    Window,
}

/// Opens a conversation, wherever it is asked for: a row, a search result, a stack of the same
/// conversation. Its row becomes the selected one, so that closing it leads back there.
pub fn open(ui: &mut Ui, key: ThreadKey, place: Where, tx: &mut Tx) {
    ui.main_mut().mailbox.selected = Some(key.clone());
    let in_window = match place {
        Where::Preferred => ui.data.app_settings.get().open_threads_in_new_windows,
        Where::Inline => false,
        Where::Window => true,
    };
    if !in_window {
        reader::open(ui, key, tx);
        note_neighbors(ui);
        return;
    }
    if ui.main().reader.is_some() {
        reader::close(ui, MAIN, tx);
    }
    ui.ask(
        MAIN,
        |service, done| service.open_thread_window(key, done),
        |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(MAIN, error.message(), tx);
            }
        },
    );
}

/// A conversation as the list has it, if it does.
pub(crate) fn listed(ui: &Ui, key: &ThreadKey) -> Option<Rc<ThreadSummary>> {
    let row = ui.main().mailbox.list.get(key)?;
    Some(Rc::clone(&row.thread))
}

// ---------------------------------------------------------------- What the list holds

/// The list is about to hold something else: another scope, place or filter. Nothing of the old list
/// stays open or selected. `nav` calls it once that has changed. A search on screen stays, and is run
/// again for the new scope.
pub(crate) fn scope_changed(ui: &mut Ui, tx: &mut Tx) {
    // The keyboard stays with whatever chose the new list.
    ui.main_mut().mailbox.selected = None;
    if ui.main().reader.is_some() {
        reader::close(ui, MAIN, tx);
    }
    feed::show(ui);
    if search::shows_results(ui) {
        search::scope_changed(ui, tx);
    }
    start_over(ui, tx);
}

/// Shows another list from its top, with nothing selected.
pub(crate) fn start_over(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    state.selected = None;
    state.checked.clear();
    state.hovered = None;
    state.painting = None;
    state.neighbors = None;
    state.label_menu.close();
    state.generation += 1;
    state.is_emptied = false;
    state.list = list::List::default();
    state.scroll.jump(LIST, 0.0, tx);
    refresh(ui, tx);
}

/// Reads the list from the start. Choosing the mailbox on screen again, and Reload, do it. The rows
/// stay until the answer is there.
pub fn reload(ui: &mut Ui, tx: &mut Tx) {
    feed::reload(ui);
    ui.main_mut().mailbox.scroll.jump(LIST, 0.0, tx);
}

/// Works out the rows anew. Whoever changes what the list holds calls it afterwards, and
/// `tx.animated()` before it if the change did not start from this window's input.
pub(crate) fn refresh(ui: &mut Ui, tx: &mut Tx) {
    let list = list::of(rows_now(ui), &ui.clock.dates());
    replace(ui, list, tx);
}

fn replace(ui: &mut Ui, list: list::List, tx: &mut Tx) {
    let before = std::mem::replace(&mut ui.main_mut().mailbox.list, list);
    selection::follow(ui, &before, tx);
    note_neighbors(ui);
    let state = &mut ui.main_mut().mailbox;
    state.is_emptied = state.list.is_empty() && (state.is_emptied || !before.is_empty());
    state.scroll.hold(LIST, &before, &state.list, tx);
    scroll::read_on(ui);
}

fn rows_now(ui: &Ui) -> Vec<Rc<ThreadSummary>> {
    if search::shows_results(ui) {
        shown(&ui.data.pending, search::results_found(ui)).collect()
    } else {
        list::of_mailbox(ui)
    }
}

/// The engine changed rows: applies the changes, in order, to the cached list if its places hold them.
/// Returns whether that shows.
pub(crate) fn threads_changed(ui: &mut Ui, changes: &[ThreadListChange], tx: &mut Tx) -> bool {
    let was_loading = ui.main().mailbox.feed.is_loading();
    if !feed::apply(ui, changes) || search::shows_results(ui) {
        return false;
    }
    let list = list::of(rows_now(ui), &ui.clock.dates());
    let state = &ui.main().mailbox;
    if list::is_same(&list, &state.list) && state.feed.is_loading() == was_loading {
        return false;
    }
    tx.animated();
    replace(ui, list, tx);
    true
}

/// Accounts were connected or disconnected. Drops cached lists and reads the one in view anew.
pub(crate) fn accounts_changed(ui: &mut Ui, tx: &mut Tx) {
    count_minutes(ui);
    if feed::accounts_changed(ui) {
        start_over(ui, tx);
    }
}

/// Headings and dates say "Today", so they are drawn again when the day changes.
fn count_minutes(ui: &mut Ui) {
    if ui.clock.is_fixed() || std::mem::replace(&mut ui.main_mut().mailbox.has_clock, true) {
        return;
    }
    let dates = ui.clock.dates();
    next_minute(ui, (dates.day(ui.clock.now()), dates.time_zone().clone()));
}

fn next_minute(ui: &Ui, before: (jiff::civil::Date, jiff::tz::TimeZone)) {
    ui.after(MAIN, Duration::from_mins(1), move |ui, tx| {
        if !ui.main().mailbox.has_clock {
            return;
        }
        let dates = ui.clock.dates();
        let today = (dates.day(ui.clock.now()), dates.time_zone().clone());
        if today == before {
            tx.live_only();
        } else {
            refresh(ui, tx);
        }
        next_minute(ui, today);
    });
}

// ---------------------------------------------------------------- Beside an open conversation

fn note_neighbors(ui: &mut Ui) {
    let Some(from) = ui.reader(MAIN).map(|reader| reader.key().clone()) else {
        return;
    };
    let state = &mut ui.main_mut().mailbox;
    if let Some(at) = state.list.position(&from) {
        let rows = state.list.rows();
        let key = |at: Option<usize>| Some(rows.get(at?)?.key.clone());
        state.neighbors = Some(Neighbors {
            next: key(Some(at + 1)),
            previous: key(at.checked_sub(1)),
            from,
        });
    }
}

fn neighbor(ui: &Ui, direction: Direction) -> Option<&ThreadKey> {
    let state = &ui.main().mailbox;
    let open = ui.reader(MAIN)?.key();
    let neighbors = state.neighbors.as_ref()?;
    let key = match direction {
        Direction::Forward => neighbors.next.as_ref(),
        Direction::Back => neighbors.previous.as_ref(),
    }?;
    (neighbors.from == *open && state.list.position(key).is_some()).then_some(key)
}

/// Opens the conversation after or before the open one, as the list had them when it was opened, even
/// if that one has since left the list.
pub fn move_conversation(ui: &mut Ui, direction: Direction, tx: &mut Tx) {
    let Some(key) = neighbor(ui, direction).cloned() else {
        return;
    };
    let state = &mut ui.main_mut().mailbox;
    if let Some(row) = state.list.get(&key) {
        state.scroll.center(LIST, row, tx);
    }
    open(ui, key, Where::Inline, tx);
    // Whoever goes on once is likely to go on.
    let next = neighbor(ui, direction).cloned();
    ahead::expect(ui, next.as_ref(), ahead::AFTERWARDS);
}

/// Gives the keyboard back to the selected row, or to the row that took the place of one that left.
/// `reader` calls it once an open conversation has closed, unless the focus went elsewhere.
pub(crate) fn focus_selected(ui: &mut Ui, tx: &mut Tx) {
    let state = &mut ui.main_mut().mailbox;
    state.neighbors = None;
    let is_elsewhere = tx.focused().is_some() && !tx.focus_within(CONTENT);
    let selected = state.selected.as_ref();
    if let Some(row) = selected.and_then(|key| state.list.get(key)) {
        state.scroll.show(LIST, row, tx);
        if !is_elsewhere {
            tx.focus_when_shown(LIST, false);
        }
    }
}
