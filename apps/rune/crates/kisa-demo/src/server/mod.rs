//! Mail servers held in memory: one per account, answering the engine's IMAP and SMTP ports.
//!
//! A server is one of two kinds, and [`ServerKind`] says how they differ. Nothing here touches a
//! network or a disk.

mod command;
mod hooks;
mod mailbox;
mod message;
mod session;
mod state;
mod transport;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use kisa_contracts::EpochMs;
use kisa_mail::ids::{AccountId, Uid, UidValidity};
use kisa_mail::session::{FetchFields, FetchedMessage, ImapMailbox, UidSelection, WatchOutcome};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub use command::{Command, Failure, Service};
pub use hooks::Hold;
pub use message::Message;
pub use session::MemorySession;
use state::State;
pub use transport::MemoryServers;

/// The demo's servers offer neither `IDLE` nor `CONDSTORE`, as in the TypeScript app: the engine
/// polls them and reads flags again. A test adds those to try the other way.
pub const FOLDER_SERVER_CAPABILITIES: &[&str] = &["IMAP4REV1", "MOVE", "SPECIAL-USE", "UIDPLUS"];
pub const GMAIL_SERVER_CAPABILITIES: &[&str] =
    &["IMAP4REV1", "MOVE", "SPECIAL-USE", "UIDPLUS", "X-GM-EXT-1"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKind {
    /// Folders, with a copy of a message in each folder it is in.
    Folders,
    /// Every message once in All Mail, Spam or Trash, with its labels and Gmail's own message and
    /// conversation ids. The other mailboxes are names only, as the Gmail dialect reads none of
    /// them; what happens to mail with the Inbox label is still reported to a client waiting in
    /// the Inbox.
    Gmail,
}

/// A mailbox a server starts with.
#[derive(Clone, Copy, Debug)]
pub struct Folder<'a> {
    pub path: &'a str,
    /// False for a name that only holds other mailboxes, as `[Gmail]` does.
    pub selectable: bool,
    /// The special-use attribute that says what the folder is for, such as `\Sent`.
    pub special_use: Option<&'a str>,
}

impl<'a> Folder<'a> {
    pub const fn named(path: &'a str) -> Self {
        Self {
            path,
            selectable: true,
            special_use: None,
        }
    }

    pub const fn special(path: &'a str, special_use: &'a str) -> Self {
        Self {
            path,
            selectable: true,
            special_use: Some(special_use),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ServerOptions<'a> {
    pub account_id: AccountId,
    /// In upper case. `CONDSTORE` and `IDLE` change what the server answers and what the engine
    /// asks.
    pub capabilities: &'a [&'a str],
    /// Whether the server keeps a copy of the mail its SMTP side accepts, as Gmail and Outlook do.
    /// Otherwise Kisa appends one itself.
    pub files_sent_mail: bool,
    pub folders: &'a [Folder<'a>],
    pub kind: ServerKind,
}

/// How a message is filed in a mailbox.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    pub flags: Vec<String>,
    /// On Gmail, the labels the message carries, such as `\Inbox`.
    pub gmail_labels: Vec<String>,
    /// On Gmail, its id; the next free one when left out. Every server counts from the same
    /// number, so two accounts can hold the same id for different mail.
    pub gmail_message_id: Option<String>,
    /// On Gmail, the conversation it belongs to; when left out, that of the mail it answers, else
    /// its own.
    pub gmail_thread_id: Option<String>,
    pub internal_date: EpochMs,
}

/// One mailbox of [`MemoryServer::snapshot`].
#[derive(Clone, Debug)]
pub struct HeldMailbox {
    pub mailbox: ImapMailbox,
    pub messages: Vec<FetchedMessage>,
    pub uid_validity: UidValidity,
}

/// One account's mail server. Clones are the same server.
#[derive(Clone)]
pub struct MemoryServer {
    account_id: AccountId,
    capabilities: Arc<HashSet<String>>,
    state: Arc<Mutex<State>>,
}

impl MemoryServer {
    pub fn new(options: ServerOptions<'_>) -> Self {
        let mut state = State::new(
            options.account_id.clone(),
            options.kind,
            options.files_sent_mail,
        );
        state.has_condstore = options.capabilities.contains(&"CONDSTORE");

        for folder in options.folders {
            state.add_mailbox(*folder);
        }

        Self {
            account_id: options.account_id,
            capabilities: Arc::new(
                options
                    .capabilities
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
            ),
            state: Arc::new(Mutex::new(state)),
        }
    }

    pub fn account_id(&self) -> &AccountId {
        &self.account_id
    }

    /// A connection that is already signed in. The engine opens its own through
    /// [`MemoryServers`].
    pub fn session(&self) -> MemorySession {
        MemorySession::new(self.clone())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ------------------------------------------------------------ mail

    /// Files a message in a mailbox, as delivery or another client would, and returns its UID.
    ///
    /// # Panics
    ///
    /// When the server has no such mailbox, as every method here that names one does.
    pub fn deliver(&self, path: &str, message: Message, delivery: Delivery) -> Uid {
        self.lock()
            .file(path, message, delivery)
            .unwrap_or_else(|_| no_mailbox(path))
    }

    /// Takes a message its account sent, as the provider's SMTP server does, and keeps a copy
    /// where the provider keeps sent mail, if it keeps one.
    pub fn accept_sent(&self, raw: &[u8]) {
        self.lock().accept_sent(Message::parse(raw), now());
    }

    // ------------------------------------------------------------ what other clients do

    pub fn set_flags(&self, path: &str, uid: Uid, flags: &[&str]) {
        self.lock()
            .change_flags(path, uid, |held| *held = strings(flags))
            .unwrap_or_else(|_| no_mailbox(path));
    }

    pub fn set_gmail_labels(&self, path: &str, uid: Uid, labels: &[&str]) {
        self.lock()
            .change_labels(path, uid, |held| *held = strings(labels))
            .unwrap_or_else(|_| no_mailbox(path));
    }

    pub fn expunge(&self, path: &str, uid: Uid) {
        self.lock()
            .remove(path, &[uid])
            .unwrap_or_else(|_| no_mailbox(path));
    }

    /// Copies a message into `destination`, as another client would.
    pub fn copy_message(&self, path: &str, uid: Uid, destination: &str) {
        self.transfer(path, uid, destination, false);
    }

    /// Moves a message: it leaves `path` and arrives in `destination` under a new UID.
    pub fn move_message(&self, path: &str, uid: Uid, destination: &str) {
        self.transfer(path, uid, destination, true);
    }

    fn transfer(&self, path: &str, uid: Uid, destination: &str, removes_original: bool) {
        let mut state = self.lock();
        let uid_validity = state
            .mailbox(path)
            .unwrap_or_else(|_| no_mailbox(path))
            .uid_validity;
        state
            .copy(path, uid_validity, &[uid], destination, removes_original)
            .unwrap_or_else(|_| no_mailbox(destination));
    }

    pub fn add_mailbox(&self, path: &str) {
        self.lock().add_mailbox(Folder::named(path));
    }

    /// Deletes a mailbox. Gmail takes a deleted label off its messages without saying that they
    /// changed.
    pub fn remove_mailbox(&self, path: &str) {
        self.lock().remove_mailbox(path);
    }

    /// Renames a mailbox and those under it, which keep their UIDVALIDITY. Gmail relabels the
    /// messages without saying that they changed.
    pub fn rename_mailbox(&self, path: &str, destination: &str) {
        self.lock().rename_mailbox(path, destination);
    }

    // ------------------------------------------------------------ what servers do

    /// A mailbox rebuilt by its server: another UIDVALIDITY, and every message under a new UID.
    pub fn reset_uid_validity(&self, path: &str) {
        self.lock()
            .reset_uid_validity(path)
            .unwrap_or_else(|_| no_mailbox(path));
    }

    /// Leaves a gap in the UIDs, as servers do after expunges.
    pub fn skip_uids(&self, path: &str, count: u32) {
        self.lock()
            .mailbox(path)
            .unwrap_or_else(|_| no_mailbox(path))
            .skip_uids(count);
    }

    /// Changes flags without a new mod-sequence or a report: what the server holds when the cache
    /// has a flag wrong and nothing says so.
    pub fn set_flags_unreported(&self, path: &str, uid: Uid, flags: &[&str]) {
        self.lock()
            .mailbox(path)
            .unwrap_or_else(|_| no_mailbox(path))
            .set_flags_unreported(uid, strings(flags));
    }

    /// Added to every UNSEEN count, for a server whose count is not exact.
    pub fn miscount_unseen(&self, by: u32) {
        self.lock().miscounted_unseen = by;
    }

    /// Keeps a mailbox and leaves it out of the list, as Gmail does with one the user hid from mail
    /// apps ("Show in IMAP").
    pub fn hide(&self, path: &str) {
        self.lock().unlisted.insert(path.to_owned());
    }

    pub fn show(&self, path: &str) {
        self.lock().unlisted.remove(path);
    }

    /// Refuses these addresses as recipients, whatever is sent.
    pub fn refuse_recipients(&self, addresses: &[&str]) {
        self.lock().refused_recipients = strings(addresses).into_iter().collect();
    }

    /// Closes every open connection. Commands and waits under way on them fail as lost.
    pub fn drop_connections(&self) {
        let ended = std::mem::replace(&mut self.lock().connections, CancellationToken::new());
        ended.cancel();
    }

    // ------------------------------------------------------------ waiting clients

    /// Tells the clients waiting in `path` that something happened there, as `IDLE` does. The
    /// server reports every change it holds by itself.
    pub fn report(&self, path: &str, outcome: WatchOutcome) {
        self.lock().report(path, outcome);
    }

    /// Lets every wait run out, as its clock would.
    pub fn end_watches(&self) {
        self.lock().end_watches();
    }

    /// Resolves once a client begins waiting after this call, so that a test can act then.
    pub fn next_watch(&self) -> impl Future<Output = ()> + use<> {
        let (began, waiting) = oneshot::channel();
        self.lock().watch_began = Some(began);

        async move {
            waiting
                .await
                .expect("the server outlives the test that waits for it");
        }
    }

    // ------------------------------------------------------------ what it holds and was asked

    pub fn has_mailbox(&self, path: &str) -> bool {
        self.lock().has_mailbox(path)
    }

    pub fn holds(&self, path: &str, uid: Uid) -> bool {
        self.lock()
            .mailbox(path)
            .is_ok_and(|mailbox| mailbox.holds(uid))
    }

    /// Everything the server holds, as one fetch of every message in every mailbox would answer:
    /// what a cache is held against.
    pub fn snapshot(&self, fields: &FetchFields) -> Vec<HeldMailbox> {
        let state = self.lock();
        let everything = UidSelection::Range { from: 1, to: None };

        state
            .mailboxes
            .iter()
            .map(|mailbox| HeldMailbox {
                mailbox: mailbox.info.clone(),
                messages: mailbox.fetch(&everything, fields, None, state.has_condstore),
                uid_validity: mailbox.uid_validity,
            })
            .collect()
    }

    /// Starts a new list of the commands carried out, for [`commands`](Self::commands).
    pub fn record_commands(&self) {
        self.lock().recorded = Some(Vec::new());
    }

    /// The commands carried out since [`record_commands`](Self::record_commands), in order. One
    /// that failed before the server acted is not among them.
    pub fn commands(&self) -> Vec<Command> {
        self.lock().recorded.clone().unwrap_or_default()
    }

    /// The same commands, each as one line.
    pub fn calls(&self) -> Vec<String> {
        self.commands().iter().map(ToString::to_string).collect()
    }
}

fn no_mailbox(path: &str) -> ! {
    panic!("the server has no mailbox {path}")
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn now() -> EpochMs {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(0))
}
