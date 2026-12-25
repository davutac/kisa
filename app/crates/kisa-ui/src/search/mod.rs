//! Searching mail: the bar over the window, which suggests while one types, and the results, which
//! take the place of the mailbox's list until they are cleared.
//!
//! - [`query`]: what a search is for, and how one writes it
//! - [`run`]: asking the index, for the bar and for the results
//! - [`words`]: having a model make filters of plain words
//! - [`asking`]: having a model answer a question from the mail
//! - [`bar`], [`list`], [`completions`]: the bar
//!
//! The bar edits a copy of the query, so the list only changes when it is told to show all results.
//! Those are drawn by `mailbox`, whose rows, selection and actions they share.

mod asking;
mod bar;
mod completions;
mod list;
mod query;
mod run;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod words;

pub(crate) use asking::progressed;

use crate::hotkeys::Command;
use crate::mailbox::{self, Placeholder, Shows, Trailing, Where};
use crate::nav::{self, Page};
use crate::shell::{self, SEARCH_BUTTON};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    IndexStatus, SearchField, SearchRequest, ThreadKey, ThreadListChange, ThreadSummary,
};
use kisa_kit::Look;
use query::Query;
use run::{Found, Which};
use rune::{Cx, El, Tx};
use std::rc::Rc;

/// The list is virtual, so it can hold a deep result.
const MOST_RESULTS: u32 = 200;

#[derive(Default)]
pub struct State {
    /// The bar is a dialog: nothing else hears a key while it is open.
    is_open: bool,
    /// Empty while it is closed.
    bar: bar::Bar,
    /// The search whose results the list shows.
    shown: Option<Query>,
    results: Found,
    /// An answer whose conversation is being read.
    kept: Option<Rc<asking::Answered>>,
    /// Counts everything that was asked, so that a late answer is known as one.
    turns: u64,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.is_open
    }
}

/// Whether the bar is open.
pub fn is_open(ui: &Ui) -> bool {
    ui.main().search.is_open()
}

/// Whether results stand where the mailbox's list would.
pub fn shows_results(ui: &Ui) -> bool {
    ui.main().search.shown.is_some()
}

/// Opens the bar, holding the query of the results on screen if there are any. Closing it gives the
/// keyboard back to where it was.
pub fn open(ui: &mut Ui, _tx: &mut Tx) {
    let state = &mut ui.main_mut().search;
    if !state.is_open {
        let query = state.shown.clone().unwrap_or_default();
        state.is_open = true;
        state.bar = bar::Bar::new(query);
        asking::bring_back(ui);
        bar::update(ui);
    }
}

/// Ends the search, so that the mailbox's list is back. The page, the scope and an open conversation
/// stay.
pub fn exit(ui: &mut Ui, tx: &mut Tx) {
    if ui.main_mut().search.shown.take().is_none() {
        return;
    }
    run::search(ui, Which::Results, None);
    ui.main_mut().search.results = Found::default();
    let state = ui.main();
    let selected = state
        .reader
        .is_some()
        .then(|| state.mailbox.selected.clone());
    mailbox::start_over(ui, tx);
    ui.main_mut().mailbox.selected = selected.flatten();
}

/// Ends the search and goes back to its button.
fn clear(ui: &mut Ui, tx: &mut Tx) {
    close(ui);
    exit(ui, tx);
    tx.focus_when_shown(SEARCH_BUTTON, tx.by_keys());
}

/// Closes the bar and leaves results on screen as they are.
pub(crate) fn close(ui: &mut Ui) {
    asking::leave(ui);
    let state = &mut ui.main_mut().search;
    state.is_open = false;
    state.bar = bar::Bar::default();
}

/// Fills the list with everything the query finds. The sidebar comes with it, because it names the
/// search and has the button that ends it.
fn show_all(ui: &mut Ui, query: Query, tx: &mut Tx) {
    close(ui);
    shell::reveal_sidebar(ui);
    shell::name_search(ui, query.format());
    nav::show_page(ui, Page::Mailbox, tx);
    let state = &mut ui.main_mut().search;
    state.shown = Some(query);
    state.results = Found::default();
    // Closes what is open and selects nothing, as for any other list, and asks for this one.
    mailbox::scope_changed(ui, tx);
}

fn open_thread(ui: &mut Ui, key: ThreadKey, tx: &mut Tx) {
    asking::keep(ui);
    close(ui);
    mailbox::open(ui, key, Where::Preferred, tx);
    if ui.main().reader.is_some() {
        nav::show_page(ui, Page::Mailbox, tx);
    }
}

/// The scope on screen is another one: searches in it.
pub(crate) fn scope_changed(ui: &mut Ui, _tx: &mut Tx) {
    let Some(query) = &ui.main().search.shown else {
        return;
    };
    let live = query.live();
    let request = live.is_ready().then(|| request(ui, live, MOST_RESULTS));
    run::search(ui, Which::Results, request);
}

/// What the query asks in the scope on screen.
fn request(ui: &Ui, query: Query, limit: u32) -> SearchRequest {
    let mut query = query.within(ui.main().nav.place(), ui.prefs.unread_only());
    let (received_from, received_before) = query.received(ui.clock.dates().time_zone());
    query
        .filters
        .retain(|filter| !matches!(filter.field, SearchField::After | SearchField::Before));
    SearchRequest {
        account_ids: nav::scope(ui),
        except_trash: false,
        filters: query.filters,
        limit: Some(limit),
        received_before,
        received_from,
        text: Some(query.text),
    }
}

/// Says so when days are asked for that the index has not reached: finding nothing there does not
/// mean that there is nothing.
fn not_indexed(ui: &Ui, query: &Query) -> Option<String> {
    let dates = ui.clock.dates();
    let (from, before) = query.received(dates.time_zone());
    if from.is_none() && before.is_none() {
        return None;
    }
    let scope = nav::scope(ui);
    let reached = ui
        .data
        .index
        .all()
        .iter()
        .filter(|of| of.status != IndexStatus::Complete && scope.contains(&of.account_id))
        .filter_map(|of| of.oldest_indexed_at)
        .max()?;
    from.is_none_or(|from| from < reached).then(|| {
        let month = dates.month(reached);
        format!("Mail from before {month} may not be indexed yet.")
    })
}

/// The engine changed rows: updates the ones found, and searches again. Returns whether that
/// concerned a search.
pub(crate) fn threads_changed(ui: &mut Ui, changes: &[ThreadListChange], tx: &mut Tx) -> bool {
    let in_bar = run::threads_changed(ui, Which::Bar, changes, tx);
    run::threads_changed(ui, Which::Results, changes, tx) || in_bar
}

/// The rows of the results, as the index has them.
pub(crate) fn results_found(ui: &Ui) -> &[Rc<ThreadSummary>] {
    ui.main().search.results.threads()
}

pub(crate) fn is_loading(ui: &Ui) -> bool {
    ui.main().search.results.is_loading()
}

/// Searches once more, after a failure or for Reload.
pub(crate) fn retry(ui: &mut Ui, tx: &mut Tx) {
    run::retry(ui, Which::Results);
    mailbox::refresh(ui, tx);
}

/// The bar, while it is open. `shell` calls it.
pub fn bar(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) {
    if is_open(ui) {
        bar::view(ui, look, cx, layer);
    }
}

/// The results, in place of `mailbox::view` while [`shows_results`].
pub fn results(ui: &Ui, look: Look, _cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let state = &ui.main().search;
    let found = &state.results;
    let is_ready = state
        .shown
        .as_ref()
        .is_some_and(|query| query.live().is_ready());
    let missing = state
        .shown
        .as_ref()
        .and_then(|query| not_indexed(ui, &query.live()));
    let placeholder = if let Some(error) = found.error() {
        Placeholder::Failed {
            title: "Could not search your mail",
            error: error.to_owned(),
        }
    } else if found.is_loading() {
        Placeholder::Loading("Searching your mail…")
    } else if is_ready {
        let advice = missing.as_deref();
        Placeholder::search(
            "No indexed mail matches",
            advice.unwrap_or("Try another word or remove a filter."),
        )
    } else {
        Placeholder::search("Keep typing", "Search starts after two characters.")
    };
    let trailing = if found.has_more() {
        Trailing::Note(format!("Showing the top {MOST_RESULTS} matches"))
    } else {
        missing.map_or(Trailing::None, Trailing::Note)
    };
    let shows = Shows {
        name: "Search results".to_owned(),
        omitted: None,
        placeholder,
        trailing,
    };
    mailbox::list_view(ui, look, layer, shows)
}

/// `AppSearchMail`, `MailboxClearSearch`, `SearchReadWords` and `SearchAskMailbox`.
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    match command {
        Command::AppSearchMail => !ui.is_covered(MAIN),
        Command::MailboxClearSearch => shows_results(ui),
        Command::SearchReadWords => words::can_read(ui),
        Command::SearchAskMailbox => asking::can_ask(ui),
        _ => false,
    }
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    match command {
        Command::AppSearchMail => open(ui, tx),
        Command::MailboxClearSearch => clear(ui, tx),
        Command::SearchReadWords => words::read(ui),
        Command::SearchAskMailbox => asking::ask(ui),
        _ => {}
    }
}
