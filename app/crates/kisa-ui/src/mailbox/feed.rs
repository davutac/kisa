//! The mailbox's conversations as the cache holds them: read a page at a time, kept up to date by the
//! engine's events, and remembered for every mailbox visited, so that returning to one shows it at
//! once.
//!
//! Rows here are the engine's own. What is under way is laid over them in [`list`](super::list), which
//! also leaves out those that the mailbox does not hold. They stay here because Undo may bring them
//! back.

use super::refresh;
use crate::data::labels;
use crate::nav;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AccountId, MailboxPlace, Reply, ThreadCursor, ThreadKey, ThreadListChange, ThreadPage,
    ThreadPageRequest, ThreadSummary,
};
use kisa_shared::places::{is_listed_in, place_key};
use rune::Tx;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Which conversations a list is of.
#[derive(Clone)]
pub(super) struct Scope {
    pub accounts: Vec<AccountId>,
    pub place: MailboxPlace,
    pub unread_only: bool,
}

impl Scope {
    fn of(ui: &Ui) -> Self {
        Self {
            accounts: nav::scope(ui),
            place: ui.main().nav.place().clone(),
            unread_only: ui.prefs.unread_only(),
        }
    }

    /// Neither the order of the accounts nor the case of a label tells two lists apart.
    fn is_same(&self, other: &Self) -> bool {
        self.accounts.len() == other.accounts.len()
            && self.accounts.iter().all(|id| other.accounts.contains(id))
            && self.unread_only == other.unread_only
            && place_key(&self.place) == place_key(&other.place)
    }

    pub fn holds(&self, thread: &ThreadSummary) -> bool {
        self.accounts.contains(&thread.account_id)
            && is_listed_in(&thread.places, &self.place)
            && (!self.unread_only || thread.is_unread)
    }

    fn request(&self, cursor: Option<ThreadCursor>) -> ThreadPageRequest {
        ThreadPageRequest {
            account_ids: self.accounts.clone(),
            cursor,
            mailbox: Some(self.place.clone()),
            unread_only: self.unread_only,
        }
    }
}

/// Newest first, as the cache's page query orders them.
pub(super) fn compare(one: &ThreadSummary, other: &ThreadSummary) -> Ordering {
    other
        .latest_at
        .cmp(&one.latest_at)
        .then_with(|| one.account_id.cmp(&other.account_id))
        .then_with(|| one.thread_id.cmp(&other.thread_id))
}

fn is_beyond(thread: &ThreadSummary, cursor: &ThreadCursor) -> bool {
    cursor
        .latest_at
        .cmp(&thread.latest_at)
        .then_with(|| thread.account_id.cmp(&cursor.account_id))
        .then_with(|| thread.thread_id.cmp(&cursor.thread_id))
        .is_gt()
}

/// The rows read so far. `cursor` is where the next page starts, so every conversation down to it is
/// here and none beyond it: a row that an event names further down waits for its page. Without that,
/// a page read from such a row would leave out everything between.
#[derive(Clone, Default)]
struct Rows {
    threads: Vec<Rc<ThreadSummary>>,
    cursor: Option<ThreadCursor>,
    /// A first page has been read. Before that there may be rows from events, and no cursor.
    is_read: bool,
}

impl Rows {
    fn merge(&mut self, page: Vec<ThreadSummary>) {
        let named: HashSet<ThreadKey> = page.iter().map(ThreadSummary::key).collect();
        self.threads.retain(|thread| !named.contains(&thread.key()));
        self.threads.extend(page.into_iter().map(Rc::new));
        self.threads.sort_by(|one, other| compare(one, other));
    }

    fn append(&mut self, page: ThreadPage) {
        self.merge(page.threads);
        self.cursor = page.next_cursor;
    }

    /// Lays a first page that was just read over the rows. Within its range it is the truth, so a row
    /// it lacks has left the mailbox even if no event said so. Rows of later pages stay.
    fn replace_first(&mut self, page: ThreadPage) {
        self.threads.retain(|thread| {
            let end = page.next_cursor.as_ref();
            end.is_some_and(|end| is_beyond(thread, end))
        });
        if self.threads.is_empty() || !self.is_read {
            self.cursor = page.next_cursor;
        }
        self.is_read = true;
        self.merge(page.threads);
    }

    /// Adds what a first page has and the rows lack. For a page that may be older than a change that
    /// came while it was read: dropping rows on its word could drop new mail.
    fn add_first(&mut self, page: ThreadPage) {
        let known: HashSet<ThreadKey> = self.threads.iter().map(|thread| thread.key()).collect();
        if !self.is_read {
            self.cursor = page.next_cursor;
        }
        self.is_read = true;
        let is_new = |thread: &ThreadSummary| !known.contains(&thread.key());
        self.merge(page.threads.into_iter().filter(is_new).collect());
    }

    fn apply(&mut self, changes: &[ThreadListChange], accounts: &[AccountId]) {
        let latest = latest(changes, accounts);
        if latest.is_empty() {
            return;
        }
        self.threads
            .retain(|thread| !latest.contains_key(&thread.key()));
        let cursor = self.cursor.as_ref();
        let arrived = latest.into_values().flatten();
        self.threads.extend(
            arrived
                .filter(|thread| cursor.is_none_or(|cursor| !is_beyond(thread, cursor)))
                .cloned()
                .map(Rc::new),
        );
        self.threads.sort_by(|one, other| compare(one, other));
    }
}

/// What the changes leave each conversation of these accounts as. `None`: gone.
pub(crate) fn latest<'a>(
    changes: &'a [ThreadListChange],
    accounts: &[AccountId],
) -> HashMap<ThreadKey, Option<&'a ThreadSummary>> {
    changes
        .iter()
        .map(|change| match change {
            ThreadListChange::Upsert(thread) => (thread.key(), Some(thread)),
            ThreadListChange::Remove(key) => (key.clone(), None),
        })
        .filter(|(key, _)| accounts.contains(&key.account_id))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Loading {
    #[default]
    None,
    First,
    Next,
}

#[derive(Default)]
pub(super) struct Feed {
    scope: Option<Scope>,
    rows: Rows,
    loading: Loading,
    /// What the last read failed with, and whether it was of a later page.
    failure: Option<(String, bool)>,
    /// Lists visited before.
    kept: Vec<(Scope, Rows)>,
    /// Answers to an older read are not used.
    read: u64,
    /// Changes to the rows in scope so far.
    changes: u64,
}

impl Feed {
    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }

    pub fn threads(&self) -> &[Rc<ThreadSummary>] {
        &self.rows.threads
    }

    pub fn has_more(&self) -> bool {
        self.rows.cursor.is_some()
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_ref().map(|(message, _)| message.as_str())
    }

    /// The first rows are here, and a page after them could not be read.
    pub fn is_next_failed(&self) -> bool {
        matches!(self.failure, Some((_, true)))
    }

    /// Nothing is known of this mailbox yet.
    pub fn is_first_load(&self) -> bool {
        self.loading == Loading::First && self.rows.threads.is_empty()
    }

    pub fn is_loading(&self) -> bool {
        match self.loading {
            Loading::None => false,
            Loading::First => self.is_first_load(),
            Loading::Next => true,
        }
    }

    /// Puts the list on screen away. One that failed to load is read afresh the next time.
    fn keep(&mut self) {
        let Some(scope) = self.scope.take() else {
            return;
        };
        self.kept.retain(|(kept, _)| !kept.is_same(&scope));
        let rows = std::mem::take(&mut self.rows);
        if self.failure.is_none() && rows.is_read {
            self.kept.push((scope, rows));
        }
    }
}

// ---------------------------------------------------------------- Reading

/// Shows the mailbox that `nav` is at: what is remembered of it at once, and then what the cache has.
pub(super) fn show(ui: &mut Ui) {
    let scope = Scope::of(ui);
    let feed = &mut ui.main_mut().mailbox.feed;
    if feed.scope.as_ref().is_none_or(|old| !old.is_same(&scope)) {
        feed.keep();
        let kept = feed
            .kept
            .iter()
            .find(|(kept, _)| kept.is_same(&scope))
            .map(|(_, rows)| rows.clone());
        feed.rows = kept.unwrap_or_default();
    }
    feed.scope = Some(scope);
    read_first(ui, false);
}

/// Reads everything anew. The rows on screen stay until they are answered for.
pub(super) fn reload(ui: &mut Ui) {
    ui.main_mut().mailbox.feed.kept.clear();
    read_first(ui, false);
}

/// Forgets the lists of accounts that are gone, and reads the one on screen if it is another now.
/// Answers whether it is.
pub(super) fn accounts_changed(ui: &mut Ui) -> bool {
    let connected = ui.data.accounts.ids();
    let scope = Scope::of(ui);
    let feed = &mut ui.main_mut().mailbox.feed;
    feed.kept
        .retain(|(scope, _)| scope.accounts.iter().all(|id| connected.contains(id)));
    if feed.scope.as_ref().is_some_and(|old| old.is_same(&scope)) {
        return false;
    }
    feed.scope
        .take_if(|scope| !scope.accounts.iter().all(|id| connected.contains(id)));
    show(ui);
    true
}

fn read_first(ui: &mut Ui, is_repeat: bool) {
    let feed = &mut ui.main_mut().mailbox.feed;
    feed.read += 1;
    feed.failure = None;
    let (read, changes) = (feed.read, feed.changes);
    let Some(scope) = feed
        .scope
        .clone()
        .filter(|scope| !scope.accounts.is_empty())
    else {
        feed.loading = Loading::None;
        return;
    };
    feed.loading = Loading::First;
    let request = scope.request(None);
    ui.ask(
        MAIN,
        |service, done| service.list_cached_thread_page(request, done),
        move |ui, reply, tx| first_answered(ui, read, changes, is_repeat, reply, tx),
    );
}

fn first_answered(
    ui: &mut Ui,
    read: u64,
    changes: u64,
    is_repeat: bool,
    reply: Reply<ThreadPage>,
    tx: &mut Tx,
) {
    let feed = &mut ui.main_mut().mailbox.feed;
    if feed.read != read {
        return;
    }
    feed.loading = Loading::None;
    let had_rows = !feed.rows.threads.is_empty();
    let mut again = false;
    let mut accounts = Vec::new();
    match reply {
        Err(error) => feed.failure = Some((error.message().to_owned(), false)),
        Ok(page) => {
            accounts = mentioned_labels(&page.threads);
            if feed.changes == changes {
                feed.rows.replace_first(page);
            } else {
                feed.rows.add_first(page);
                again = !is_repeat;
            }
        }
    }
    ensure_labels(ui, accounts);
    if had_rows {
        tx.animated();
    }
    refresh(ui, tx);
    if again {
        read_first(ui, true);
    }
}

/// As if the next page could not be read, for a scene: the service answers before it could fail.
#[cfg(any(test, feature = "scenes"))]
pub(super) fn fail_next_page(ui: &mut Ui) {
    ui.main_mut().mailbox.feed.failure = Some(("Could not load mail".to_owned(), true));
}

/// Reads the page after the last one, if there is one and nothing is being read.
pub(super) fn read_next(ui: &mut Ui) {
    let feed = &mut ui.main_mut().mailbox.feed;
    let (Some(scope), Some(cursor)) = (&feed.scope, &feed.rows.cursor) else {
        return;
    };
    if feed.loading != Loading::None {
        return;
    }
    let request = scope.request(Some(cursor.clone()));
    let read = feed.read;
    feed.loading = Loading::Next;
    feed.failure = None;
    ui.ask(
        MAIN,
        |service, done| service.list_cached_thread_page(request, done),
        move |ui, reply: Reply<ThreadPage>, tx| {
            let feed = &mut ui.main_mut().mailbox.feed;
            if feed.read != read {
                return;
            }
            feed.loading = Loading::None;
            let mut accounts = Vec::new();
            match reply {
                Err(error) => feed.failure = Some((error.message().to_owned(), true)),
                Ok(page) => {
                    accounts = mentioned_labels(&page.threads);
                    feed.rows.append(page);
                }
            }
            ensure_labels(ui, accounts);
            refresh(ui, tx);
        },
    );
}

/// Applies the engine's changes to every list that holds the account, so that none comes back as it
/// was. Answers whether the one on screen may look different.
pub(super) fn apply(ui: &mut Ui, changes: &[ThreadListChange]) -> bool {
    let arrived: Vec<_> = changes
        .iter()
        .filter_map(|change| match change {
            ThreadListChange::Upsert(thread) => {
                Some((thread.account_id.clone(), thread.labels.clone()))
            }
            ThreadListChange::Remove(_) => None,
        })
        .collect();
    let feed = &mut ui.main_mut().mailbox.feed;
    for (scope, rows) in &mut feed.kept {
        rows.apply(changes, &scope.accounts);
    }
    let Some(scope) = &feed.scope else {
        return false;
    };
    let is_relevant = changes.iter().any(|change| {
        let account_id = match change {
            ThreadListChange::Upsert(thread) => &thread.account_id,
            ThreadListChange::Remove(key) => &key.account_id,
        };
        scope.accounts.contains(account_id)
    });
    if is_relevant {
        feed.changes += 1;
        feed.rows.apply(changes, &scope.accounts);
        ensure_labels(ui, arrived);
    }
    is_relevant
}

fn mentioned_labels(threads: &[ThreadSummary]) -> Vec<(AccountId, Vec<String>)> {
    threads
        .iter()
        .map(|thread| (thread.account_id.clone(), thread.labels.clone()))
        .collect()
}

/// Mail can carry a label that is newer than the catalog, whose colour is then read.
pub(crate) fn ensure_labels(ui: &mut Ui, mentioned: Vec<(AccountId, Vec<String>)>) {
    for (account_id, names) in mentioned {
        let user = names
            .iter()
            .filter(|name| !crate::data::label_names::is_system(name));
        labels::ensure(ui, &account_id, user);
    }
}
