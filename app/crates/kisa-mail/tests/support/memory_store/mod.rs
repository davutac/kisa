//! The cache in memory, one per test, with the rules the SQLite store keeps: labels follow the
//! copies, rows follow the messages, and progress is saved with the work it covers.
//!
//! `port.rs` is the store as the engine sees it. What is here is for tests: reading rows back, and
//! damaging the cache in ways only a lost write could.

mod port;
mod rows;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use kisa_mail::ids::{AccountId, LabelId, MessageId, ThreadId, Uid, UidValidity};
use kisa_mail::listing::ConversationPlaces;
use kisa_mail::store::{
    LocationChange, MailboxRecord, MessageLocation, MessageMetadata, MessageStructure, TakenCopies,
    UserLabel,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyState {
    Failed,
    None,
    Ready,
}

#[derive(Clone)]
pub struct CachedMessage {
    pub body: BodyState,
    pub html: Option<String>,
    pub label_ids: Vec<LabelId>,
    pub metadata: MessageMetadata,
    pub structure: Option<MessageStructure>,
    pub text: Option<String>,
}

/// A copy, with the UIDVALIDITY its UID was read under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedCopy {
    pub location: MessageLocation,
    pub path: String,
    pub uid_validity: UidValidity,
}

/// A conversation as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRow {
    pub is_unread: bool,
    pub label_ids: Vec<LabelId>,
    pub message_count: usize,
    pub places: ConversationPlaces,
}

#[derive(Default)]
struct Cache {
    copies: BTreeMap<(String, Uid), CachedCopy>,
    labels: Vec<UserLabel>,
    mailboxes: BTreeMap<String, MailboxRecord>,
    messages: BTreeMap<MessageId, CachedMessage>,
    threads: BTreeMap<ThreadId, ThreadRow>,
    /// Rows of copies, messages and conversations written.
    writes: usize,
}

#[derive(Default)]
pub struct MemoryStore {
    accounts: Mutex<HashMap<AccountId, Cache>>,
    origins: Mutex<HashMap<AccountId, HashMap<MessageId, TakenCopies>>>,
}

impl MemoryStore {
    fn accounts(&self) -> MutexGuard<'_, HashMap<AccountId, Cache>> {
        self.accounts
            .lock()
            .expect("no test panics holding the cache")
    }

    fn with<A>(&self, account_id: &AccountId, run: impl FnOnce(&mut Cache) -> A) -> A {
        run(self.accounts().entry(account_id.clone()).or_default())
    }

    // ------------------------------------------------------------ reading back

    pub fn thread(&self, account_id: &AccountId, thread_id: &str) -> Option<ThreadRow> {
        self.with(account_id, |cache| cache.threads.get(thread_id).cloned())
    }

    pub fn threads(&self, account_id: &AccountId) -> BTreeMap<ThreadId, ThreadRow> {
        self.with(account_id, |cache| cache.threads.clone())
    }

    pub fn message(&self, account_id: &AccountId, message_id: &str) -> Option<CachedMessage> {
        self.with(account_id, |cache| cache.messages.get(message_id).cloned())
    }

    pub fn messages(&self, account_id: &AccountId) -> Vec<CachedMessage> {
        self.with(account_id, |cache| {
            cache.messages.values().cloned().collect()
        })
    }

    /// By mailbox, then UID.
    pub fn copies(&self, account_id: &AccountId) -> Vec<CachedCopy> {
        self.with(account_id, |cache| cache.copies.values().cloned().collect())
    }

    /// The cached UIDs of a mailbox, ascending.
    pub fn uids_in(&self, account_id: &AccountId, path: &str) -> Vec<Uid> {
        self.copies(account_id)
            .into_iter()
            .filter(|copy| copy.path == path)
            .map(|copy| copy.location.uid)
            .collect()
    }

    pub fn mailboxes(&self, account_id: &AccountId) -> Vec<MailboxRecord> {
        self.with(account_id, |cache| {
            cache.mailboxes.values().cloned().collect()
        })
    }

    pub fn user_labels(&self, account_id: &AccountId) -> Vec<UserLabel> {
        self.with(account_id, |cache| cache.labels.clone())
    }

    pub fn writes(&self, account_id: &AccountId) -> usize {
        self.with(account_id, |cache| cache.writes)
    }

    // ------------------------------------------------------------ damage

    /// Loses the copies of a mailbox at these UIDs, as a write that never happened would.
    pub fn lose_copies(&self, account_id: &AccountId, path: &str, lost: impl Fn(Uid) -> bool) {
        self.with(account_id, |cache| {
            cache
                .copies
                .retain(|(held_in, uid), _| held_in != path || !lost(*uid));
        });
    }

    /// Adds a copy the server does not have: the one at `like`, again under `uid`.
    pub fn add_ghost_copy(&self, account_id: &AccountId, path: &str, like: Uid, uid: Uid) {
        self.with(account_id, |cache| {
            let mut ghost = cache.copies[&(path.to_owned(), like)].clone();
            ghost.location.uid = uid;
            cache.copies.insert((path.to_owned(), uid), ghost);
        });
    }

    pub fn set_skeleton_floor(&self, account_id: &AccountId, path: &str, floor: Uid) {
        self.with(account_id, |cache| {
            let record = cache.mailboxes.get_mut(path).expect("a cached mailbox");
            record.skeleton_floor = Some(floor);
        });
    }
}

/// What `apply_location_changes` keeps of a report.
struct NewFlags {
    change: LocationChange,
    label_ids: Vec<LabelId>,
}
