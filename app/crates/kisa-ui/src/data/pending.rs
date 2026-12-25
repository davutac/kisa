//! Changes to mail that wait for the server, laid over the cached rows whenever they are drawn.
//!
//! Cached rows are never edited, so a refused change goes away by itself, and the list, search
//! results, an open conversation and another window agree without telling each other. Only
//! `mailbox::actions` begins and settles changes.
//!
//! The engine saves each change before it asks the server, so one can outlive the window that made it,
//! and Kisa itself. It tells of those nobody here waits for, and they are laid over the rows as well.
//!
//! Everything is keyed by account and thread: two accounts can hold a thread of the same id.

use super::label_names::{INBOX, SENT, SPAM, STARRED, TRASH, UNREAD, has, is_system, with_state};
use kisa_contracts::{
    AccountId, BulkOperation, LabelId, MailThread, ThreadKey, ThreadSummary, WaitingChange,
};
use kisa_shared::places::{ListingFacts, listing_places};
use std::collections::{BTreeMap, HashSet};

/// A change as it will look once the server has it.
#[derive(Clone, PartialEq, Eq)]
pub enum Change {
    SetReadState {
        is_unread: bool,
    },
    SetLabel {
        applied: bool,
        id: LabelId,
        /// Conversations carry the user's labels by name.
        name: String,
    },
    Trash,
    MoveToInbox,
    MoveToSpam,
    DeleteForever,
}

impl Change {
    /// What to ask the engine for.
    pub fn operation(&self) -> BulkOperation {
        match self {
            Self::SetReadState { is_unread } => BulkOperation::SetReadState {
                is_unread: *is_unread,
            },
            Self::SetLabel { applied, id, .. } => BulkOperation::SetLabel {
                applied: *applied,
                label_id: id.clone(),
            },
            Self::Trash => BulkOperation::Trash,
            Self::MoveToInbox => BulkOperation::MoveToInbox,
            Self::MoveToSpam => BulkOperation::MoveToSpam,
            Self::DeleteForever => BulkOperation::DeleteForever,
        }
    }

    fn of_waiting(waiting: WaitingChange) -> Self {
        match waiting.operation {
            BulkOperation::SetReadState { is_unread } => Self::SetReadState { is_unread },
            BulkOperation::SetLabel { applied, label_id } => Self::SetLabel {
                applied,
                name: waiting
                    .label_name
                    .unwrap_or_else(|| label_id.as_str().to_owned()),
                id: label_id,
            },
            BulkOperation::Trash => Self::Trash,
            BulkOperation::MoveToInbox => Self::MoveToInbox,
            BulkOperation::MoveToSpam => Self::MoveToSpam,
            BulkOperation::DeleteForever => Self::DeleteForever,
        }
    }

    /// Whether this decides the same thing about a conversation as an earlier change, so that nothing is
    /// left to see of that one.
    fn replaces(&self, earlier: &Self) -> bool {
        self.decides() == earlier.decides()
    }

    fn decides(&self) -> Decides<'_> {
        match self {
            Self::SetReadState { .. } => Decides::ReadState,
            Self::SetLabel { id, .. } if id.as_str() != INBOX => Decides::Label(id),
            _ => Decides::Place,
        }
    }

    /// Read state is the one change that moves a conversation nowhere.
    fn moves(&self) -> bool {
        !matches!(self, Self::SetReadState { .. })
    }

    /// False once the conversation is deleted, which leaves the labels as they were.
    fn apply(&self, is_unread: &mut bool, labels: &mut Vec<String>) -> bool {
        match self {
            Self::DeleteForever => return false,
            Self::MoveToInbox => move_to(labels, INBOX, &[SPAM, TRASH]),
            Self::MoveToSpam => move_to(labels, SPAM, &[INBOX]),
            Self::Trash => move_to(labels, TRASH, &[INBOX]),
            Self::SetLabel { applied, name, .. } => *labels = with_state(labels, name, *applied),
            Self::SetReadState { is_unread: unread } => {
                *is_unread = *unread;
                *labels = with_state(labels, UNREAD, *unread);
            }
        }
        true
    }
}

#[derive(PartialEq, Eq)]
enum Decides<'a> {
    Label(&'a LabelId),
    /// Archiving counts here too.
    Place,
    ReadState,
}

fn move_to(labels: &mut Vec<String>, added: &str, removed: &[&str]) {
    labels.retain(|label| label != added && !removed.contains(&label.as_str()));
    labels.push(added.to_owned());
}

/// Where the engine will list a conversation with these labels. A prediction, shown only until it
/// answers; the places it sends then take over.
fn predict_places(labels: &[String]) -> Vec<String> {
    let user_labels: Vec<String> = labels
        .iter()
        .filter(|label| !is_system(label))
        .cloned()
        .collect();
    listing_places(&ListingFacts {
        is_in_inbox: has(labels, INBOX),
        is_in_sent: has(labels, SENT),
        is_in_spam: has(labels, SPAM),
        is_in_trash: has(labels, TRASH),
        is_starred: has(labels, STARRED),
        user_labels: &user_labels,
    })
}

/// Names one change until it is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a change that is never settled stays on screen for good"]
pub struct PendingId(u64);

struct Entry {
    id: PendingId,
    threads: HashSet<ThreadKey>,
    change: Change,
}

#[derive(Default)]
pub struct Pending {
    /// Oldest first, which is the order they apply in.
    entries: Vec<Entry>,
    /// The entries and the waiting changes are numbered together, as they come.
    issued: u64,
    /// What the engine still has to do that nobody here waits for, for each account, oldest first.
    waiting: BTreeMap<AccountId, Vec<Waiting>>,
}

struct Waiting {
    id: i64,
    /// Its place among the entries, by when this window heard of it.
    number: u64,
    threads: HashSet<ThreadKey>,
    change: Change,
}

impl Pending {
    /// Shows a change until [`settle`](Self::settle).
    pub(crate) fn begin(
        &mut self,
        threads: impl IntoIterator<Item = ThreadKey>,
        change: Change,
    ) -> PendingId {
        self.issued += 1;
        let id = PendingId(self.issued);
        self.entries.push(Entry {
            id,
            threads: threads.into_iter().collect(),
            change,
        });
        id
    }

    /// The server has answered: from now on the cache speaks.
    ///
    /// `changed` are the conversations it changed. An earlier change to them that decided the same is
    /// over too, though it may still wait for another account's server.
    pub(crate) fn settle(&mut self, id: PendingId, changed: &[ThreadKey]) {
        let Some(at) = self.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let settled = self.entries.remove(at);
        for earlier in &mut self.entries[..at] {
            if settled.change.replaces(&earlier.change) {
                earlier.threads.retain(|key| !changed.contains(key));
            }
        }
    }

    /// The engine told what it still has to do for an account.
    pub(crate) fn set_waiting(&mut self, account_id: &AccountId, changes: Vec<WaitingChange>) {
        let known: BTreeMap<i64, u64> = self
            .waiting
            .get(account_id)
            .into_iter()
            .flatten()
            .map(|waiting| (waiting.id, waiting.number))
            .collect();
        let waiting: Vec<_> = changes
            .into_iter()
            .map(|mut change| Waiting {
                id: change.id,
                number: known.get(&change.id).copied().unwrap_or_else(|| {
                    self.issued += 1;
                    self.issued
                }),
                threads: std::mem::take(&mut change.threads)
                    .into_iter()
                    .map(|thread_id| ThreadKey {
                        account_id: account_id.clone(),
                        thread_id,
                    })
                    .collect(),
                change: Change::of_waiting(change),
            })
            .collect();
        if waiting.is_empty() {
            self.waiting.remove(account_id);
        } else {
            self.waiting.insert(account_id.clone(), waiting);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.waiting.is_empty()
    }

    /// Whether [`row`](Self::row) would show this conversation any different. A long list asks first,
    /// and leaves the rest of its rows as they are.
    pub fn is_changing(&self, key: &ThreadKey) -> bool {
        self.of(key).next().is_some()
    }

    /// The changes to a conversation, in the order the user made them.
    fn of(&self, key: &ThreadKey) -> impl Iterator<Item = &Change> {
        let waiting = self
            .waiting
            .get(&key.account_id)
            .into_iter()
            .flatten()
            .map(|waiting| (waiting.number, &waiting.threads, &waiting.change));
        let entries = self
            .entries
            .iter()
            .map(|entry| (entry.id.0, &entry.threads, &entry.change));
        let mut changes: Vec<_> = waiting
            .chain(entries)
            .filter(|(_, threads, _)| threads.contains(key))
            .map(|(number, _, change)| (number, change))
            .collect();
        changes.sort_by_key(|(number, _)| *number);

        changes.into_iter().map(|(_, change)| change)
    }

    /// A row as it is shown. `None`: a change deletes it. Draw every row of a list, and decide what
    /// the list holds, from this.
    pub fn row(&self, thread: &ThreadSummary) -> Option<ThreadSummary> {
        let mut shown = thread.clone();
        if self.is_empty() {
            return Some(shown);
        }
        let mut moves = false;
        for change in self.of(&thread.key()) {
            if !change.apply(&mut shown.is_unread, &mut shown.labels) {
                return None;
            }
            moves |= change.moves();
        }
        // Only a change that moves it replaces the places the engine sent.
        if moves {
            shown.places = predict_places(&shown.labels);
        }
        Some(shown)
    }

    /// An open conversation's labels and places as they are shown. Deleting it leaves them as they
    /// were: whoever deletes it also closes it.
    pub fn open_thread(&self, thread: &MailThread) -> (Vec<String>, Vec<String>) {
        let key = ThreadKey {
            account_id: thread.account_id.clone(),
            thread_id: thread.thread_id.clone(),
        };
        let mut labels = thread.labels.clone();
        let mut is_unread = has(&labels, UNREAD);
        let mut moves = false;
        for change in self.of(&key) {
            moves |= change.apply(&mut is_unread, &mut labels) && change.moves();
        }
        let places = if moves {
            predict_places(&labels)
        } else {
            thread.places.clone()
        };
        (labels, places)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kisa_contracts::{AccountId, ThreadId};

    fn thread(account: &str, labels: &[&str]) -> ThreadSummary {
        let labels: Vec<String> = labels.iter().map(ToString::to_string).collect();
        ThreadSummary {
            account_id: AccountId::new(account).expect("an id"),
            attachments: Vec::new(),
            from: String::new(),
            has_attachments: false,
            has_one_time_code: false,
            is_unread: has(&labels, UNREAD),
            latest_at: 0,
            message_count: 1,
            places: predict_places(&labels),
            labels,
            snippet: String::new(),
            subject: String::new(),
            thread_id: ThreadId::new("same").expect("an id"),
        }
    }

    #[test]
    fn a_change_shows_only_in_its_own_account() {
        let (one, other) = (thread("a@x.test", &[INBOX]), thread("b@x.test", &[INBOX]));
        let mut pending = Pending::default();
        let _ = pending.begin([one.key()], Change::DeleteForever);

        assert!(pending.row(&one).is_none());
        assert_eq!(pending.row(&other), Some(other));
    }

    #[test]
    fn settling_one_change_keeps_the_others_and_brings_back_the_cached_row() {
        let row = thread("a@x.test", &[INBOX, UNREAD]);
        let mut pending = Pending::default();
        let trash = pending.begin([row.key()], Change::Trash);
        let read = pending.begin([row.key()], Change::SetReadState { is_unread: false });

        let shown = pending.row(&row).expect("a row");
        assert_eq!(shown.places, ["trash"]);
        assert!(!shown.is_unread);

        pending.settle(trash, &[row.key()]);
        let shown = pending.row(&row).expect("a row");
        assert_eq!(shown.places, row.places);
        assert!(!shown.is_unread);

        pending.settle(read, &[row.key()]);
        assert_eq!(pending.row(&row), Some(row));
    }
}
