//! One account on the fake server, with an empty cache, and the mail the tests put there.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kisa_mail::ids::{AccountId, LabelId, MessageId, ThreadId, Uid};
use kisa_mail::mutations::{
    Applied, Found, KnownCopy, SavedAction, ThreadAction, apply_saved_action,
};
use kisa_mail::session::{BodyStructureNode, EnvelopeAddress, MessageEnvelope};
use kisa_mail::store::{DialectKind, ThreadChanges};
use kisa_mail::sync::{
    Discovery, SyncObserver, SyncScope, body_step, merge_thread_changes, relabel_step,
    skeleton_step, sync_account,
};
use kisa_mail::{Fut, MailError};

use super::fake_server::{FakeImapServer, FakeMessage, FakeSession, MailboxSeed, strings};
use super::sqlite_store::{CachedCopy, CachedMail, CachedMessage, ThreadRow};

/// An action on what the cache holds of these conversations now.
pub async fn act_on_threads(
    scope: &mut SyncScope<'_>,
    threads: &[ThreadId],
    action: &ThreadAction,
) -> Result<ThreadChanges, MailError> {
    let message_ids = messages_of(scope, threads).await?;

    act_on_messages(scope, &message_ids, action).await
}

pub async fn act_on_messages(
    scope: &mut SyncScope<'_>,
    message_ids: &[MessageId],
    action: &ThreadAction,
) -> Result<ThreadChanges, MailError> {
    match carry_out(scope, message_ids, action).await? {
        Applied::Done(changes) => Ok(changes),
        waits => panic!("the action was not carried out: {waits:?}"),
    }
}

/// An action as the app carries it out the first time it asks the server.
pub async fn carry_out(
    scope: &mut SyncScope<'_>,
    message_ids: &[MessageId],
    action: &ThreadAction,
) -> Result<Applied, MailError> {
    let copies = scope
        .store
        .message_locations(&scope.account_id, message_ids)
        .await?;
    let known: Vec<_> = copies.iter().map(KnownCopy::from).collect();
    let saved = SavedAction {
        action,
        found: &Found::default(),
        known: &known,
        message_ids,
        was_begun: false,
    };

    apply_saved_action(scope, saved, |_, _| async { Ok(true) }).await
}

pub async fn messages_of(
    scope: &SyncScope<'_>,
    threads: &[ThreadId],
) -> Result<Vec<MessageId>, MailError> {
    let copies = scope
        .store
        .thread_locations(&scope.account_id, threads)
        .await?;

    Ok(copies.into_iter().map(|copy| copy.message_id).collect())
}

pub async fn set_thread_read(
    scope: &mut SyncScope<'_>,
    thread: &ThreadId,
    read: bool,
) -> Result<ThreadChanges, MailError> {
    let threads = std::slice::from_ref(thread);

    act_on_threads(scope, threads, &ThreadAction::SetRead { read }).await
}

pub const ALL_MAIL: &str = "[Gmail]/All Mail";
pub const SPAM: &str = "[Gmail]/Spam";
pub const TRASH: &str = "[Gmail]/Trash";

pub const GMAIL_CAPABILITIES: &[&str] = &["CONDSTORE", "IDLE", "X-GM-EXT-1"];
pub const ICLOUD_CAPABILITIES: &[&str] = &["CONDSTORE", "IDLE"];

/// Outlook.com's capabilities as its server lists them before sign-in: no CONDSTORE and no
/// SPECIAL-USE.
pub const OUTLOOK_CAPABILITIES: &[&str] = &[
    "CHILDREN",
    "ID",
    "IDLE",
    "LITERAL+",
    "MOVE",
    "NAMESPACE",
    "SASL-IR",
    "UIDPLUS",
    "UNSELECT",
];

pub const GMAIL_MAILBOXES: &[MailboxSeed] = &[
    folder("INBOX"),
    MailboxSeed {
        path: "[Gmail]",
        selectable: false,
        special_use: None,
    },
    special(ALL_MAIL, "\\All"),
    special(SPAM, "\\Junk"),
    special(TRASH, "\\Trash"),
    special("[Gmail]/Sent Mail", "\\Sent"),
    folder("Work"),
];

pub const ICLOUD_MAILBOXES: &[MailboxSeed] = &[
    folder("INBOX"),
    special("Sent Messages", "\\Sent"),
    special("Junk", "\\Junk"),
    special("Deleted Messages", "\\Trash"),
    special("Archive", "\\Archive"),
    folder("Receipts"),
];

/// Outlook's folders; the IMAP adapter gives them their roles from a table of names.
pub const OUTLOOK_MAILBOXES: &[MailboxSeed] = &[
    folder("INBOX"),
    special("Sent Items", "\\Sent"),
    special("Deleted Items", "\\Trash"),
    special("Junk Email", "\\Junk"),
    special("Drafts", "\\Drafts"),
    special("Archive", "\\Archive"),
];

pub const fn folder(path: &'static str) -> MailboxSeed {
    MailboxSeed {
        path,
        selectable: true,
        special_use: None,
    }
}

pub const fn special(path: &'static str, special_use: &'static str) -> MailboxSeed {
    MailboxSeed {
        path,
        selectable: true,
        special_use: Some(special_use),
    }
}

pub fn account_id() -> AccountId {
    AccountId::new("test@example.com").expect("an address")
}

pub fn thread_id(id: &str) -> ThreadId {
    ThreadId::new(id).expect("an id")
}

pub fn message_id(id: &str) -> MessageId {
    MessageId::new(id).expect("an id")
}

// ---------------------------------------------------------------- The account

/// One account, its server and its cache. Every use of [`scope`](Account::scope) is a new piece
/// of work over the same connection.
pub struct Account {
    pub dialect: DialectKind,
    pub server: FakeImapServer,
    pub session: FakeSession,
    pub store: Arc<CachedMail>,
}

impl Account {
    pub fn on(server: FakeImapServer, dialect: DialectKind) -> Self {
        Self {
            dialect,
            session: server.session(),
            server,
            store: Arc::new(CachedMail::default()),
        }
    }

    /// Gmail, filing what moves into INBOX in All Mail as it does.
    pub fn gmail() -> Self {
        Self::on(
            FakeImapServer::new(GMAIL_MAILBOXES, GMAIL_CAPABILITIES, Some(ALL_MAIL)),
            DialectKind::Gmail,
        )
    }

    /// iCloud's folders, on a server with mod-sequences.
    pub fn icloud() -> Self {
        Self::generic(ICLOUD_MAILBOXES, ICLOUD_CAPABILITIES)
    }

    /// iCloud's folders, on a server without mod-sequences.
    pub fn icloud_without_condstore() -> Self {
        Self::generic(ICLOUD_MAILBOXES, &["IDLE"])
    }

    pub fn outlook() -> Self {
        Self::generic(OUTLOOK_MAILBOXES, OUTLOOK_CAPABILITIES)
    }

    pub fn generic(mailboxes: &[MailboxSeed], capabilities: &[&str]) -> Self {
        Self::on(
            FakeImapServer::new(mailboxes, capabilities, None),
            DialectKind::Generic,
        )
    }

    pub fn scope(&mut self) -> SyncScope<'_> {
        SyncScope::new(
            account_id(),
            self.dialect,
            self.store.as_ref(),
            &mut self.session,
        )
    }

    /// The same account over a connection of its own, as a wait beside the user's work has.
    pub fn beside(&self) -> Self {
        Self {
            dialect: self.dialect,
            server: self.server.clone(),
            session: self.server.session(),
            store: Arc::clone(&self.store),
        }
    }

    // ------------------------------------------------------------ work

    pub async fn pass(&mut self) -> Result<ThreadChanges, MailError> {
        sync_account(&mut self.scope()).await
    }

    /// A pass that is told `observer` what it saves.
    pub async fn pass_with(
        &mut self,
        observer: &dyn SyncObserver,
    ) -> Result<ThreadChanges, MailError> {
        let mut scope = self.scope();
        scope.observer = Some(observer);
        sync_account(&mut scope).await
    }

    /// One complete pass plus every skeleton step, as a first connect does.
    pub async fn sync_fully(&mut self) {
        self.pass().await.expect("the pass ends");
        self.walk().await.expect("the walk ends");
    }

    /// Every skeleton step.
    pub async fn walk(&mut self) -> Result<(), MailError> {
        for _ in 0..200 {
            if skeleton_step(&mut self.scope()).await?.is_none() {
                return Ok(());
            }
        }

        panic!("the walk did not finish")
    }

    /// Every step of a label or flag reread, and how many read something.
    pub async fn relabel_fully(&mut self) -> Result<usize, MailError> {
        for step in 0..200 {
            if relabel_step(&mut self.scope()).await?.is_none() {
                return Ok(step);
            }
        }

        panic!("the reread did not finish")
    }

    pub async fn bodies(&mut self) -> Result<Option<ThreadChanges>, MailError> {
        body_step(&mut self.scope(), None).await
    }

    pub async fn act(
        &mut self,
        thread: &ThreadId,
        action: ThreadAction,
    ) -> Result<ThreadChanges, MailError> {
        act_on_threads(&mut self.scope(), std::slice::from_ref(thread), &action).await
    }

    // ------------------------------------------------------------ the cache

    pub fn thread(&self, id: &str) -> ThreadRow {
        self.store
            .thread(&account_id(), id)
            .expect("the conversation is listed")
    }

    pub fn has_thread(&self, id: &str) -> bool {
        self.store.thread(&account_id(), id).is_some()
    }

    pub fn thread_labels(&self, id: &str) -> Vec<String> {
        label_names(&self.thread(id).label_ids)
    }

    pub fn message(&self, id: &str) -> Option<CachedMessage> {
        self.store.message(&account_id(), id)
    }

    /// The cached message with this subject.
    pub fn by_subject(&self, subject: &str) -> Option<CachedMessage> {
        self.store
            .messages(&account_id())
            .into_iter()
            .find(|message| message.metadata.subject == subject)
    }

    /// The ids of the cached message with this subject.
    pub fn ids(&self, subject: &str) -> (MessageId, ThreadId) {
        let metadata = self.by_subject(subject).expect("cached mail").metadata;

        (metadata.message_id, metadata.thread_id)
    }

    pub fn copies_of(&self, id: &MessageId) -> Vec<CachedCopy> {
        let mut copies = self.store.copies(&account_id());
        copies.retain(|copy| copy.location.message_id == *id);
        copies
    }

    /// The mailbox of each copy of a message.
    pub fn paths_of(&self, id: &MessageId) -> Vec<String> {
        self.copies_of(id)
            .into_iter()
            .map(|copy| copy.path)
            .collect()
    }

    pub fn uids_in(&self, path: &str) -> Vec<Uid> {
        self.store.uids_in(&account_id(), path)
    }

    /// The ids of every listed conversation.
    pub fn threads(&self) -> Vec<ThreadId> {
        self.store.threads(&account_id()).into_keys().collect()
    }

    pub fn unread_threads(&self) -> usize {
        self.store
            .threads(&account_id())
            .values()
            .filter(|row| row.is_unread)
            .count()
    }

    /// Where the reread of each mailbox's labels has got to, for those with one under way.
    pub fn label_cursors(&self) -> Vec<(String, Uid)> {
        self.store
            .mailboxes(&account_id())
            .into_iter()
            .filter_map(|record| record.label_cursor.map(|cursor| (record.path, cursor)))
            .collect()
    }
}

pub fn label_names(labels: &[LabelId]) -> Vec<String> {
    labels
        .iter()
        .map(|label| label.as_str().to_owned())
        .collect()
}

/// The kind of a failure, or `done`.
pub fn ending<T>(result: &Result<T, MailError>) -> &'static str {
    match result {
        Ok(_) => "done",
        Err(MailError::Connection { .. }) => "connection",
        Err(MailError::MailboxMissing { .. }) => "mailbox missing",
        Err(MailError::Protocol { .. }) => "protocol",
        Err(MailError::Hidden { .. }) => "hidden",
        Err(_) => "another failure",
    }
}

// ---------------------------------------------------------------- What work reports

/// Keeps what a piece of work told its observer.
#[derive(Default)]
pub struct Recorder {
    discoveries: Mutex<Vec<Discovery>>,
    salvaged: Mutex<Vec<ThreadChanges>>,
}

impl Recorder {
    pub fn discoveries(&self) -> Vec<Discovery> {
        self.discoveries.lock().expect("no panic holds it").clone()
    }

    /// What failing work handed over, merged.
    pub fn salvaged(&self) -> ThreadChanges {
        merge_thread_changes(self.salvaged.lock().expect("no panic holds it").clone())
    }
}

impl SyncObserver for Recorder {
    fn discovered<'s>(&'s self, discovery: &'s Discovery) -> Fut<'s, ()> {
        let mut discoveries = self.discoveries.lock().expect("no panic holds it");
        discoveries.push(discovery.clone());

        Box::pin(std::future::ready(()))
    }

    fn refreshed<'s>(
        &'s self,
        _scope: &'s mut SyncScope<'_>,
        _changes: ThreadChanges,
    ) -> Fut<'s, Result<(), MailError>> {
        panic!("a pass does not refresh")
    }

    fn salvaged(&self, saved: ThreadChanges) -> Fut<'_, ()> {
        self.salvaged.lock().expect("no panic holds it").push(saved);

        Box::pin(std::future::ready(()))
    }
}

// ---------------------------------------------------------------- Mail

fn envelope(message_id: &str, subject: &str) -> MessageEnvelope {
    let person = |address: &str, name: Option<&str>| EnvelopeAddress {
        address: Some(address.to_owned()),
        name: name.map(ToOwned::to_owned),
    };

    MessageEnvelope {
        from: vec![person("sender@example.com", Some("Sender"))],
        message_id: Some(format!("<{message_id}@example.com>")),
        subject: Some(subject.to_owned()),
        to: vec![person("test@example.com", None)],
        ..MessageEnvelope::default()
    }
}

/// A read message in Gmail's Inbox, with an HTML body. `id` is a number, and later ones are newer.
pub fn gmail_message(id: &str, thread: &str) -> FakeMessage {
    FakeMessage {
        envelope: envelope(id, &format!("Subject {thread}")),
        flags: strings(&["\\Seen"]),
        gmail_labels: Some(strings(&["\\Inbox"])),
        gmail_message_id: Some(id.to_owned()),
        gmail_thread_id: Some(thread.to_owned()),
        internal_date: id.parse::<i64>().expect("a number") * 1000,
        sections: BTreeMap::from([(
            "1".to_owned(),
            b"<p>Hello &amp; <b>welcome</b> =E2=9C=93</p>".to_vec(),
        )]),
        structure: Some(BodyStructureNode {
            encoding: Some("quoted-printable".to_owned()),
            mime_type: "text/html".to_owned(),
            parameters: BTreeMap::from([("charset".to_owned(), "utf-8".to_owned())]),
            size: Some(60),
            ..BodyStructureNode::default()
        }),
        ..FakeMessage::default()
    }
}

/// A read message whose subject is its id.
pub fn generic_message(id: &str) -> FakeMessage {
    FakeMessage {
        envelope: envelope(id, id),
        flags: strings(&["\\Seen"]),
        internal_date: 1_700_000_000_000,
        ..FakeMessage::default()
    }
}

/// A reply to `parent`, as another message of its conversation.
pub fn generic_reply(id: &str, parent: &str) -> FakeMessage {
    let parent = format!("<{parent}@example.com>");
    let mut message = generic_message(id);
    message.envelope.in_reply_to = Some(parent.clone());
    message.headers = vec![("references".to_owned(), parent)];

    message
}

/// The same message with a single plain-text part.
pub fn with_text(message: FakeMessage, text: &str) -> FakeMessage {
    FakeMessage {
        sections: BTreeMap::from([("1".to_owned(), text.as_bytes().to_vec())]),
        structure: Some(BodyStructureNode {
            mime_type: "text/plain".to_owned(),
            size: Some(text.len() as u64),
            ..BodyStructureNode::default()
        }),
        ..message
    }
}

pub fn with_flags(message: FakeMessage, flags: &[&str]) -> FakeMessage {
    FakeMessage {
        flags: strings(flags),
        ..message
    }
}

pub fn with_labels(message: FakeMessage, labels: &[&str]) -> FakeMessage {
    FakeMessage {
        gmail_labels: Some(strings(labels)),
        ..message
    }
}
