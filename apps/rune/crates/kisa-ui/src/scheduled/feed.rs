//! The scheduled emails of the accounts in scope, a page at a time.
//!
//! What was read stays in memory, so that a scope seen before is there at once and is read again
//! behind the list. Answers can overtake each other: each first page has a number, and only the
//! latest, or a next page that belongs to it, is taken.

use super::list::draws_last_row;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AccountId, Reply, ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary,
};
use rune::Tx;
use std::collections::HashMap;
use std::rc::Rc;

type Scope = Vec<AccountId>;

#[derive(Default)]
pub(super) struct Feed {
    /// The accounts whose mail is shown, sorted.
    scope: Scope,
    seen: HashMap<Scope, Pages>,
    /// Counts the first pages asked for.
    asked: u64,
    is_loading: bool,
    is_reading_next: bool,
    failure: Option<String>,
}

#[derive(Default)]
struct Pages {
    items: Vec<Rc<ScheduledSummary>>,
    next: Option<String>,
}

impl Feed {
    fn pages(&self) -> Option<&Pages> {
        self.seen.get(&self.scope)
    }

    pub fn items(&self) -> &[Rc<ScheduledSummary>] {
        self.pages().map_or(&[], |pages| &pages.items)
    }

    pub fn has_more(&self) -> bool {
        self.pages().is_some_and(|pages| pages.next.is_some())
    }

    /// Nothing is known yet of what is there.
    pub fn is_loading(&self) -> bool {
        self.is_loading
    }

    pub fn is_reading_next(&self) -> bool {
        self.is_reading_next
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn forget_all(&mut self) {
        self.seen.clear();
    }

    /// One is gone from the server's side already. The list need not wait to be read again.
    pub fn remove(&mut self, key: &ScheduledKey) {
        if let Some(pages) = self.seen.get_mut(&self.scope) {
            pages.items.retain(|item| item.key != *key);
        }
    }
}

/// Turns to the scope as it is, and reads it.
pub(super) fn show(ui: &mut Ui) {
    let mut scope = match ui.main().nav.account() {
        Some(account_id) => vec![account_id.clone()],
        None => ui.data.accounts.ids(),
    };
    scope.sort();
    let feed = &mut ui.main_mut().scheduled.feed;
    feed.scope = scope;
    feed.failure = None;
    let is_new = feed.pages().is_none();
    read_first(ui, is_new);
}

/// Reads the list again. With nothing in it that shows as loading.
pub(super) fn reload(ui: &mut Ui) {
    read_first(ui, true);
}

/// Mail of this account changed. Lists that may hold it are no longer true, but the one on screen
/// stays there until it has been read again.
pub(super) fn changed(ui: &mut Ui, account_id: &AccountId, is_on_screen: bool) {
    let feed = &mut ui.main_mut().scheduled.feed;
    let scope = &feed.scope;
    feed.seen.retain(|accounts, _| {
        (is_on_screen && accounts == scope) || !accounts.contains(account_id)
    });
    if is_on_screen && scope.contains(account_id) {
        read_first(ui, false);
    }
}

fn read_first(ui: &mut Ui, shows_loading: bool) {
    let feed = &mut ui.main_mut().scheduled.feed;
    feed.asked += 1;
    feed.failure = None;
    feed.is_reading_next = false;
    let scope = feed.scope.clone();
    if scope.is_empty() {
        feed.is_loading = false;
        return;
    }
    feed.is_loading = shows_loading && feed.items().is_empty();
    read(ui, None);
}

/// Reads the next page once the last row is drawn.
pub(super) fn read_on(ui: &mut Ui) {
    let state = &ui.main().scheduled;
    if state.feed.failure.is_none() && draws_last_row(&state.list, &state.scroll) {
        read_next(ui);
    }
}

pub(super) fn read_next(ui: &mut Ui) {
    let feed = &mut ui.main_mut().scheduled.feed;
    let Some(cursor) = feed.pages().and_then(|pages| pages.next.clone()) else {
        return;
    };
    if !feed.is_reading_next {
        feed.is_reading_next = true;
        read(ui, Some(cursor));
    }
}

fn read(ui: &mut Ui, cursor: Option<String>) {
    let feed = &ui.main().scheduled.feed;
    let (scope, asked) = (feed.scope.clone(), feed.asked);
    let is_first = cursor.is_none();
    let request = ScheduledPageRequest {
        account_ids: scope.clone(),
        cursor,
    };
    ui.ask(
        MAIN,
        |service, done| service.list_scheduled_mail_page(request, done),
        move |ui, reply, tx| {
            if ui.main().scheduled.feed.asked == asked {
                answered(ui, scope, is_first, reply, tx);
            }
        },
    );
}

fn answered(ui: &mut Ui, scope: Scope, is_first: bool, reply: Reply<ScheduledPage>, tx: &mut Tx) {
    let feed = &mut ui.main_mut().scheduled.feed;
    if is_first {
        feed.is_loading = false;
    } else {
        feed.is_reading_next = false;
    }
    let page = match reply {
        Ok(page) => page,
        Err(error) => {
            feed.failure = Some(error.message().to_owned());
            return;
        }
    };
    feed.failure = None;
    let pages = feed.seen.entry(scope).or_default();
    if is_first {
        pages.items.clear();
    }
    for item in page.items {
        let item = Rc::new(item);
        match pages.items.iter_mut().find(|other| other.key == item.key) {
            Some(other) => *other = item,
            None => pages.items.push(item),
        }
    }
    pages.next = page.next_cursor;
    tx.animated();
    super::refresh(ui, tx);
}
