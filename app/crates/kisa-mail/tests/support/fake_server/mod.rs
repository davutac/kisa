//! An IMAP server in memory: what it holds, how other clients change it, and the moments a test
//! can step in at. `session.rs` is Kisa's connection to it.

mod session;

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use kisa_mail::ids::{MailboxRole, ModSeq, Uid, UidValidity};
use kisa_mail::session::{
    BodyStructureNode, FetchFields, FetchedMessage, HeaderFields, ImapMailbox, MessageEnvelope,
    UidSelection, WatchOutcome,
};
use tokio::sync::oneshot;

pub use session::FakeSession;

/// A message as a test writes it; the server assigns UIDs and mod-sequences.
#[derive(Clone, Default)]
pub struct FakeMessage {
    pub envelope: MessageEnvelope,
    pub flags: Vec<String>,
    pub gmail_labels: Option<Vec<String>>,
    pub gmail_message_id: Option<String>,
    pub gmail_thread_id: Option<String>,
    /// Header fields by name in lower case.
    pub headers: Vec<(String, String)>,
    pub internal_date: i64,
    /// Transfer-encoded section contents.
    pub sections: BTreeMap<String, Vec<u8>>,
    /// Describes the message but leaves it out of every fetch of its text.
    pub withholds_sections: bool,
    pub structure: Option<BodyStructureNode>,
}

struct Stored {
    message: FakeMessage,
    modseq: ModSeq,
}

struct FakeMailbox {
    highest_modseq: ModSeq,
    info: ImapMailbox,
    messages: BTreeMap<Uid, Stored>,
    uid_next: Uid,
    uid_validity: UidValidity,
}

/// A mailbox a server starts with.
#[derive(Clone, Copy)]
pub struct MailboxSeed {
    pub path: &'static str,
    pub selectable: bool,
    pub special_use: Option<&'static str>,
}

/// One FETCH, with what it asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchCall {
    pub changed_since: Option<ModSeq>,
    pub fields: FetchFields,
    pub path: String,
    pub selection: UidSelection,
}

/// How a STATUS fails.
#[derive(Clone, Copy)]
pub enum StatusFailure {
    /// The connection is lost under the command.
    Dropped,
    /// As a server answers for a mailbox it lists and will not open.
    Refused,
}

/// One mailbox of [`FakeImapServer::snapshot`].
pub struct HeldMailbox {
    pub mailbox: ImapMailbox,
    pub messages: Vec<FetchedMessage>,
    pub uid_validity: UidValidity,
}

type Hook<F> = Option<Arc<Mutex<Box<F>>>>;
type CallHook = dyn FnMut(&FakeImapServer, &str) + Send;
type AnswerHook = dyn FnMut(&FakeImapServer, &str) -> bool + Send;
type FetchHook = dyn FnMut(&str, &UidSelection) -> bool + Send;
type StatusHook = dyn FnMut(&str) -> Option<StatusFailure> + Send;

#[derive(Default)]
struct Hooks {
    before_command: Hook<CallHook>,
    drop_fetch: Hook<FetchHook>,
    fail_status: Hook<StatusHook>,
    lose_answer: Hook<AnswerHook>,
    on_read: Hook<CallHook>,
    on_status: Hook<CallHook>,
}

struct Watcher {
    id: u64,
    path: String,
    report: oneshot::Sender<WatchOutcome>,
}

struct State {
    calls: Vec<String>,
    fetches: Vec<FetchCall>,
    hooks: Hooks,
    mailboxes: BTreeMap<String, FakeMailbox>,
    miscounted_unseen: u32,
    modseq: ModSeq,
    next_validity: UidValidity,
    next_watcher: u64,
    statuses: Vec<String>,
    unlisted: HashSet<String>,
    watch_began: Option<oneshot::Sender<()>>,
    watchers: Vec<Watcher>,
    watches: Vec<String>,
}

/// Shared by the test and every session it opened. Hooks run with the state unlocked, so they can
/// change the server as another client would.
#[derive(Clone)]
pub struct FakeImapServer {
    capabilities: Arc<HashSet<String>>,
    /// Gmail files a message moved into INBOX in All Mail with the `\Inbox` label. Set to the All
    /// Mail path to behave that way.
    gmail_all_mail: Option<&'static str>,
    state: Arc<Mutex<State>>,
}

impl FakeImapServer {
    pub fn new(
        mailboxes: &[MailboxSeed],
        capabilities: &[&str],
        gmail_all_mail: Option<&'static str>,
    ) -> Self {
        let server = Self {
            capabilities: Arc::new(capabilities.iter().map(|name| (*name).to_owned()).collect()),
            gmail_all_mail,
            state: Arc::new(Mutex::new(State {
                calls: Vec::new(),
                fetches: Vec::new(),
                hooks: Hooks::default(),
                mailboxes: BTreeMap::new(),
                miscounted_unseen: 0,
                modseq: 100,
                next_validity: 7,
                next_watcher: 0,
                statuses: Vec::new(),
                unlisted: HashSet::new(),
                watch_began: None,
                watchers: Vec::new(),
                watches: Vec::new(),
            })),
        };

        for seed in mailboxes {
            server.lock().add(*seed, seed.path);
        }

        server
    }

    pub fn session(&self) -> FakeSession {
        FakeSession::new(self.clone())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .expect("no test panics holding the server")
    }

    fn has_condstore(&self) -> bool {
        self.capabilities.contains("CONDSTORE")
    }

    // ------------------------------------------------------------ what was asked

    pub fn calls(&self) -> Vec<String> {
        self.lock().calls.clone()
    }

    pub fn has_call(&self, call: &str) -> bool {
        self.lock().calls.iter().any(|made| made == call)
    }

    pub fn calls_starting(&self, prefix: &str) -> Vec<String> {
        let mut calls = self.calls();
        calls.retain(|call| call.starts_with(prefix));
        calls
    }

    pub fn fetches(&self) -> Vec<FetchCall> {
        self.lock().fetches.clone()
    }

    pub fn forget_fetches(&self) {
        self.lock().fetches.clear();
    }

    /// The mailbox of every STATUS, in order.
    pub fn statuses(&self) -> Vec<String> {
        self.lock().statuses.clone()
    }

    /// The mailbox of every wait a client began (IDLE).
    pub fn watches(&self) -> Vec<String> {
        self.lock().watches.clone()
    }

    // ------------------------------------------------------------ hooks

    /// Runs once, with a command that changes mail just before it is applied: the moment another
    /// client's change lands between Kisa reading its cache and sending the command.
    pub fn before_next_command(&self, change: impl FnOnce(&Self) + Send + 'static) {
        self.lock().hooks.before_command = once(change);
    }

    /// Runs once, on the next FETCH or SEARCH before it is answered.
    pub fn on_next_read(&self, change: impl FnOnce(&Self) + Send + 'static) {
        self.lock().hooks.on_read = once(change);
    }

    /// Called on each FETCH and SEARCH, before it is answered: the moment another client's change
    /// lands in the middle of a pass.
    pub fn on_read(&self, change: impl FnMut(&Self, &str) + Send + 'static) {
        self.lock().hooks.on_read = Some(Arc::new(Mutex::new(Box::new(change))));
    }

    /// Called on each STATUS, before it is answered.
    pub fn on_status(&self, change: impl FnMut(&Self, &str) + Send + 'static) {
        self.lock().hooks.on_status = Some(Arc::new(Mutex::new(Box::new(change))));
    }

    /// Makes a FETCH fail as a dropped connection would, when it returns true.
    pub fn drop_fetch(&self, fails: impl FnMut(&str, &UidSelection) -> bool + Send + 'static) {
        self.lock().hooks.drop_fetch = Some(Arc::new(Mutex::new(Box::new(fails))));
    }

    /// Fails a STATUS instead of answering it.
    pub fn fail_status(&self, fails: impl FnMut(&str) -> Option<StatusFailure> + Send + 'static) {
        self.lock().hooks.fail_status = Some(Arc::new(Mutex::new(Box::new(fails))));
    }

    /// Applies a command that changes mail and then fails it, when it returns true: a connection
    /// lost after the server acted and before it answered.
    pub fn lose_answer(&self, loses: impl FnMut(&Self, &str) -> bool + Send + 'static) {
        self.lock().hooks.lose_answer = Some(Arc::new(Mutex::new(Box::new(loses))));
    }

    pub fn clear_hooks(&self) {
        self.lock().hooks = Hooks::default();
    }

    /// Added to every UNSEEN count, for a server whose count is not exact.
    pub fn miscount_unseen(&self, by: u32) {
        self.lock().miscounted_unseen = by;
    }

    /// Keeps a mailbox and leaves it out of the list, as Gmail does with one the user hid from
    /// mail apps ("Show in IMAP").
    pub fn hide(&self, path: &str) {
        self.lock().unlisted.insert(path.to_owned());
    }

    pub fn show(&self, path: &str) {
        self.lock().unlisted.remove(path);
    }

    /// Resolves once a client begins waiting after this call, so a test can act then.
    pub fn next_watch(&self) -> impl Future<Output = ()> + use<> {
        let (began, waiting) = oneshot::channel();
        self.lock().watch_began = Some(began);

        async move { waiting.await.expect("a client began waiting") }
    }

    /// Tells the clients waiting in `path` what happened there, as IDLE does. Public for Gmail's
    /// Inbox, a view of All Mail the fake does not model: a test changes All Mail and reports it
    /// for the Inbox itself.
    pub fn report(&self, path: &str, outcome: WatchOutcome) {
        self.lock().report(path, outcome);
    }

    // ------------------------------------------------------------ what other clients do

    /// Delivers a message and returns its UID.
    pub fn deliver(&self, path: &str, message: FakeMessage) -> Uid {
        self.lock().deliver(path, message)
    }

    /// Leaves a gap in the UID space, as servers do after expunges.
    pub fn skip_uids(&self, path: &str, count: u32) {
        self.lock().mailbox(path).uid_next += count;
    }

    pub fn set_flags(&self, path: &str, uid: Uid, flags: &[&str]) {
        self.lock().set_flags(path, uid, strings(flags));
    }

    /// Changes flags without a new mod-sequence or a report: what the server holds when the cache
    /// has a flag wrong and nothing says so.
    pub fn set_flags_unreported(&self, path: &str, uid: Uid, flags: &[&str]) {
        if let Some(stored) = self.lock().mailbox(path).messages.get_mut(&uid) {
            stored.message.flags = strings(flags);
        }
    }

    pub fn set_gmail_labels(&self, path: &str, uid: Uid, labels: &[&str]) {
        self.lock().set_gmail_labels(path, uid, strings(labels));
    }

    pub fn expunge(&self, path: &str, uid: Uid) {
        let mut state = self.lock();
        state.mailbox(path).messages.remove(&uid);
        state.report(path, WatchOutcome::Changed);
    }

    /// Moves a copy: it leaves `from` and arrives in `to` under a new UID.
    pub fn move_copy(&self, from: &str, uid: Uid, to: &str) -> Uid {
        let message = self.message(from, uid);
        self.expunge(from, uid);
        self.deliver(to, message)
    }

    pub fn copy(&self, from: &str, uid: Uid, to: &str) -> Uid {
        let message = self.message(from, uid);
        self.deliver(to, message)
    }

    fn message(&self, path: &str, uid: Uid) -> FakeMessage {
        let mut state = self.lock();
        let stored = state.mailbox(path).messages.get(&uid);
        stored
            .expect("the server holds that message")
            .message
            .clone()
    }

    pub fn has_mailbox(&self, path: &str) -> bool {
        self.lock().mailboxes.contains_key(path)
    }

    pub fn holds(&self, path: &str, uid: Uid) -> bool {
        let state = self.lock();
        let mailbox = state.mailboxes.get(path);

        mailbox.is_some_and(|mailbox| mailbox.messages.contains_key(&uid))
    }

    pub fn add_mailbox(&self, path: &str) {
        self.lock().add(
            MailboxSeed {
                path: "",
                selectable: true,
                special_use: None,
            },
            path,
        );
    }

    /// Gmail takes a deleted label off its messages without a new mod-sequence.
    pub fn remove_mailbox(&self, path: &str) {
        let mut state = self.lock();
        state.mailboxes.remove(path);
        state.relabel(|label| (label != path).then(|| label.to_owned()));
    }

    /// Mailboxes under it move with it, keeping UIDVALIDITY, and Gmail relabels the messages
    /// without a new mod-sequence.
    pub fn rename_mailbox(&self, path: &str, destination: &str) {
        let renamed = |name: &str| match name.strip_prefix(path) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                format!("{destination}{rest}")
            }
            _ => name.to_owned(),
        };
        let mut state = self.lock();
        state.mailboxes = std::mem::take(&mut state.mailboxes)
            .into_iter()
            .map(|(name, mut mailbox)| {
                mailbox.info.path = renamed(&name);
                (renamed(&name), mailbox)
            })
            .collect();
        state.relabel(|label| Some(renamed(label)));
    }

    /// A mailbox rebuilt by its server: every message under a new UID.
    pub fn reset_uid_validity(&self, path: &str) {
        let mut state = self.lock();
        let mailbox = state.mailbox(path);
        let messages = std::mem::take(&mut mailbox.messages);
        mailbox.uid_validity += 1;
        mailbox.uid_next = 1;

        for stored in messages.into_values() {
            state.deliver(path, stored.message);
        }
    }

    /// Everything the server holds, as one fetch of every message in every mailbox would answer:
    /// what a cache is held against.
    pub fn snapshot(&self, fields: &FetchFields) -> Vec<HeldMailbox> {
        let has_modseq = self.has_condstore();

        self.lock()
            .mailboxes
            .values()
            .map(|mailbox| HeldMailbox {
                mailbox: mailbox.info.clone(),
                messages: mailbox
                    .messages
                    .iter()
                    .map(|(uid, stored)| to_fetched(*uid, stored, fields, has_modseq))
                    .collect(),
                uid_validity: mailbox.uid_validity,
            })
            .collect()
    }
}

impl State {
    /// Each mailbox gets a UIDVALIDITY of its own, as on a server, far enough from the next that a
    /// rebuilt mailbox never reaches another's.
    fn add(&mut self, seed: MailboxSeed, path: &str) {
        let uid_validity = self.next_validity;
        self.next_validity += 1000;
        self.mailboxes.insert(
            path.to_owned(),
            FakeMailbox {
                highest_modseq: self.modseq,
                info: ImapMailbox {
                    delimiter: "/".to_owned(),
                    flags: if seed.selectable {
                        Vec::new()
                    } else {
                        strings(&["\\Noselect"])
                    },
                    path: path.to_owned(),
                    role: MailboxRole::of(path, seed.special_use),
                    selectable: seed.selectable,
                },
                messages: BTreeMap::new(),
                uid_next: 1,
                uid_validity,
            },
        );
    }

    fn mailbox(&mut self, path: &str) -> &mut FakeMailbox {
        self.mailboxes
            .get_mut(path)
            .unwrap_or_else(|| panic!("no mailbox {path}"))
    }

    fn next_modseq(&mut self, path: &str) -> ModSeq {
        self.modseq += 1;
        let modseq = self.modseq;
        self.mailbox(path).highest_modseq = modseq;

        modseq
    }

    fn deliver(&mut self, path: &str, message: FakeMessage) -> Uid {
        let modseq = self.next_modseq(path);
        let mailbox = self.mailbox(path);
        let uid = mailbox.uid_next;
        mailbox.uid_next += 1;
        mailbox.messages.insert(uid, Stored { message, modseq });
        self.report(path, WatchOutcome::Arrived);

        uid
    }

    fn set_flags(&mut self, path: &str, uid: Uid, flags: Vec<String>) {
        if self.mailbox(path).messages.contains_key(&uid) {
            let modseq = self.next_modseq(path);

            if let Some(stored) = self.mailbox(path).messages.get_mut(&uid) {
                stored.message.flags = flags;
                stored.modseq = modseq;
            }

            self.report(path, WatchOutcome::Changed);
        }
    }

    fn set_gmail_labels(&mut self, path: &str, uid: Uid, labels: Vec<String>) {
        if self.mailbox(path).messages.contains_key(&uid) {
            let modseq = self.next_modseq(path);

            if let Some(stored) = self.mailbox(path).messages.get_mut(&uid) {
                stored.message.gmail_labels = Some(labels);
                stored.modseq = modseq;
            }
        }
    }

    fn report(&mut self, path: &str, outcome: WatchOutcome) {
        for watcher in self.watchers.extract_if(.., |watcher| watcher.path == path) {
            // Fails only for a wait that was abandoned meanwhile.
            let _ = watcher.report.send(outcome);
        }
    }

    /// Rewrites Gmail labels everywhere, as Gmail does on rename or delete.
    fn relabel(&mut self, change: impl Fn(&str) -> Option<String>) {
        for mailbox in self.mailboxes.values_mut() {
            for stored in mailbox.messages.values_mut() {
                if let Some(labels) = &mut stored.message.gmail_labels {
                    *labels = labels.iter().filter_map(|label| change(label)).collect();
                }
            }
        }
    }
}

fn once<F>(change: F) -> Hook<CallHook>
where
    F: FnOnce(&FakeImapServer) + Send + 'static,
{
    let mut change = Some(change);

    Some(Arc::new(Mutex::new(Box::new(
        move |server: &FakeImapServer, _: &str| {
            if let Some(change) = change.take() {
                change(server);
            }
        },
    ))))
}

pub fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn to_fetched(uid: Uid, stored: &Stored, fields: &FetchFields, has_modseq: bool) -> FetchedMessage {
    let message = &stored.message;
    let wants_header = |name: &str| match &fields.headers {
        HeaderFields::None => false,
        HeaderFields::All => true,
        HeaderFields::Named(names) => names.iter().any(|wanted| wanted.eq_ignore_ascii_case(name)),
    };

    FetchedMessage {
        envelope: fields.envelope.then(|| message.envelope.clone()),
        flags: if fields.flags {
            message.flags.clone()
        } else {
            Vec::new()
        },
        gmail_labels: message.gmail_labels.clone().filter(|_| fields.gmail),
        gmail_message_id: message.gmail_message_id.clone().filter(|_| fields.gmail),
        gmail_thread_id: message.gmail_thread_id.clone().filter(|_| fields.gmail),
        headers: (fields.headers != HeaderFields::None).then(|| {
            let mut block: Vec<String> = message
                .headers
                .iter()
                .filter(|(name, _)| wants_header(name))
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            block.push("\r\n".to_owned());
            block.join("\r\n").into_bytes()
        }),
        internal_date: fields.internal_date.then_some(message.internal_date),
        // A server without CONDSTORE keeps no mod-sequences.
        modseq: has_modseq.then_some(stored.modseq),
        sections: (!fields.sections.is_empty()).then(|| {
            fields
                .sections
                .iter()
                .filter_map(|section| {
                    message
                        .sections
                        .get(section)
                        .map(|value| (section.clone(), value.clone()))
                })
                .collect()
        }),
        size: fields.size.then_some(1000),
        structure: message.structure.clone().filter(|_| fields.structure),
        uid,
    }
}
