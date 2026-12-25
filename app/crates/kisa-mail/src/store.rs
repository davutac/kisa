//! The cache port, and the records it holds.

use std::collections::HashMap;

use kisa_contracts::{AccountProvider, EpochMs, named_enum, redacted_debug};
use serde::{Deserialize, Serialize};

use crate::Fut;
use crate::errors::MailError;
use crate::ids::{AccountId, LabelId, MailboxRole, MessageId, ModSeq, ThreadId, Uid, UidValidity};
use crate::session::ImapServer;
use crate::smtp::SmtpServer;

/// The local mail cache. Every write is one transaction, and every failure is
/// [`MailError::Store`].
///
/// Whether work is the user's or the background's is the adapter's to know: the engine holds one
/// store for each, over the same database.
pub trait MailStore: Send + Sync {
    fn apply_location_changes<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        changes: Vec<LocationChange>,
        progress: MailboxProgress,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    fn apply_mailbox_batch<'a>(
        &'a self,
        account_id: &'a AccountId,
        batch: MailboxBatch,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Messages without a cached body, newest first.
    fn body_candidates<'a>(
        &'a self,
        account_id: &'a AccountId,
        query: BodyCandidateQuery,
    ) -> Fut<'a, Result<Vec<BodyCandidate>, MailError>>;

    /// Deletes everything cached for an account.
    fn clear_account<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Result<(), MailError>>;

    /// Deletes messages left without any copy. Does nothing until every synced mailbox's skeleton
    /// is complete, because before then a missing copy may only be one the walk has not reached.
    fn collect_orphans<'a>(
        &'a self,
        account_id: &'a AccountId,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// What is remembered of these messages' copies, for those it is.
    fn copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, HashMap<MessageId, TakenCopies>>;

    fn find_attachment<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_id: &'a MessageId,
        section: &'a str,
    ) -> Fut<'a, Result<Option<StoredAttachment>, MailError>>;

    fn forget_copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, ()>;

    fn get_account<'a>(
        &'a self,
        account_id: &'a AccountId,
    ) -> Fut<'a, Result<Option<MailAccount>, MailError>>;

    fn get_mailboxes<'a>(
        &'a self,
        account_id: &'a AccountId,
    ) -> Fut<'a, Result<Vec<MailboxRecord>, MailError>>;

    /// The UIDs a mailbox has cached, or only those at or above `from`.
    fn location_uids<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        from: Option<Uid>,
    ) -> Fut<'a, Result<Vec<Uid>, MailError>>;

    /// How many copies a mailbox has cached, and how many of them are unread, to hold against the
    /// counts the server gives for it.
    fn mailbox_counts<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
    ) -> Fut<'a, Result<MailboxCounts, MailError>>;

    /// Lists again what was filed before the rules in [`listing`](crate::listing): the
    /// conversations a row files under Trash or Spam although they have mail outside Trash, or in
    /// the Inbox, and the messages labelled by every copy although one of their copies is in Trash
    /// or Spam. A row is rebuilt only when one of its messages changes, and a message when one of
    /// its copies does, so without this such mail would stay out of the Inbox until then.
    fn relist_hidden<'a>(
        &'a self,
        account_id: &'a AccountId,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Remembers where copies were before an action moved them into `held_in`, one of Trash, Spam and
    /// Archive, so its Undo can put them back, and forgets whatever was remembered for every other message in
    /// `moved`. Kept in memory, not in SQLite: only Undo reads it, seconds later, and after a
    /// restart a restore falls back to the Inbox.
    fn remember_copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        moved: &'a [MessageId],
        origins: &'a [CopyOrigin],
        held_in: &'a str,
    ) -> Fut<'a, ()>;

    /// Takes a deleted label off every cached copy.
    fn remove_label<'a>(
        &'a self,
        account_id: &'a AccountId,
        label_id: &'a LabelId,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Removes copies; their messages stay until [`collect_orphans`](MailStore::collect_orphans).
    fn remove_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        uids: Vec<Uid>,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Deletes these messages if no copy of them is left. Unlike
    /// [`collect_orphans`](MailStore::collect_orphans), it does not wait for skeletons: it is for
    /// messages the user deleted for good.
    fn remove_messages_without_copies<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: Vec<MessageId>,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Follows a mailbox rename on the server: the mailbox, the ones under it, their copies and
    /// their labels move to the new path and ids, keeping sync progress and label colours.
    fn rename_label<'a>(
        &'a self,
        account_id: &'a AccountId,
        rename: LabelRename,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Saves the mailbox list and label catalog. Mailboxes that disappeared lose their copies;
    /// their messages stay until [`collect_orphans`](MailStore::collect_orphans).
    fn replace_mailboxes<'a>(
        &'a self,
        account_id: &'a AccountId,
        mailboxes: Vec<MailboxRecord>,
        labels: Vec<UserLabel>,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Forgets a mailbox's copies and starts it again (UIDVALIDITY changed).
    fn reset_mailbox<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        progress: MailboxProgress,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    fn save_bodies<'a>(
        &'a self,
        account_id: &'a AccountId,
        bodies: Vec<MessageBodies>,
    ) -> Fut<'a, Result<ThreadChanges, MailError>>;

    /// Copies of a thread's messages whose bodies are not cached yet.
    fn thread_body_candidates<'a>(
        &'a self,
        account_id: &'a AccountId,
        thread_id: &'a ThreadId,
    ) -> Fut<'a, Result<Vec<BodyCandidate>, MailError>>;

    fn thread_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        thread_ids: &'a [ThreadId],
    ) -> Fut<'a, Result<Vec<ThreadLocation>, MailError>>;

    /// The copies of these messages, whichever conversation each is in by now.
    fn message_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, Result<Vec<ThreadLocation>, MailError>>;

    /// The lowest of the `count` highest cached UIDs below `below` in a mailbox, so about `count`
    /// cached copies can be read as one UID range however sparse the UIDs are. `None` when no
    /// cached copy is below `below`.
    fn uid_window_start<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        below: Uid,
        count: u32,
    ) -> Fut<'a, Result<Option<Uid>, MailError>>;
}

// ---------------------------------------------------------------- Accounts, mailboxes, labels

named_enum! {
    /// How a server's mail maps to Kisa's ids and labels. Gmail's own extensions decide it, not
    /// the host's name.
    pub enum DialectKind {
        Generic = "generic",
        Gmail = "gmail",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailAccount {
    pub account_id: AccountId,
    pub dialect: DialectKind,
    pub email: String,
    pub imap: ImapServer,
    pub provider: AccountProvider,
    pub smtp: SmtpServer,
    /// The sign-in name, usually the address.
    pub username: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserLabel {
    pub id: LabelId,
    pub name: String,
    /// The mailbox that holds the label's messages.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxRecord {
    pub delimiter: String,
    /// Where the next slice of re-read flags starts, without CONDSTORE.
    pub flag_cursor: Option<Uid>,
    pub highest_modseq: Option<ModSeq>,
    /// Gmail: while set, cached copies' labels are read again below this UID, since a label
    /// renamed elsewhere is not reported as a change to them.
    pub label_cursor: Option<Uid>,
    pub message_count: Option<u32>,
    pub path: String,
    pub role: MailboxRole,
    pub selectable: bool,
    /// Every UID at or above this has cached metadata; 1 means complete, `None` not started.
    pub skeleton_floor: Option<Uid>,
    /// Whether the engine reads this mailbox's messages.
    pub synced: bool,
    pub uid_next: Option<Uid>,
    pub uid_validity: Option<UidValidity>,
}

/// The copies of a mailbox, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MailboxCounts {
    pub copies: u32,
    pub unread: u32,
}

/// What the server last said about a mailbox, saved in the transaction of the work it covers, so
/// progress never runs ahead of data. A field that is `None` keeps its stored value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailboxProgress {
    pub flag_cursor: Option<Uid>,
    pub highest_modseq: Option<ModSeq>,
    pub label_cursor: LabelCursorUpdate,
    pub message_count: Option<u32>,
    pub skeleton_floor: Option<Uid>,
    pub uid_next: Option<Uid>,
    pub uid_validity: Option<UidValidity>,
}

/// The one progress field that can also be cleared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelCursorUpdate {
    #[default]
    Keep,
    /// The label reread is done.
    Clear,
    Set(Uid),
}

/// A user label renamed on the server, with its mailbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelRename {
    pub delimiter: String,
    pub from: LabelAt,
    pub to: LabelAt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelAt {
    pub id: LabelId,
    pub path: String,
}

// ---------------------------------------------------------------- Messages and their copies

#[derive(Clone, PartialEq, Eq)]
pub struct MailAddress {
    pub address: String,
    pub name: Option<String>,
}

redacted_debug!(MailAddress {});

/// One header field, unfolded. The stored form is this struct as JSON.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageHeader {
    pub name: String,
    pub value: String,
}

redacted_debug!(MessageHeader { name });

/// A message as the skeleton knows it: enough to list, thread and search it.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageMetadata {
    pub bcc: Vec<String>,
    pub cc: Vec<String>,
    pub first_reference: Option<String>,
    pub from: MailAddress,
    pub in_reply_to: Option<String>,
    pub message_id: MessageId,
    /// All occurrences, including duplicates. `None` until checked.
    pub otp_headers: Option<Vec<MessageHeader>>,
    pub received_at: EpochMs,
    pub reply_to: Option<String>,
    pub rfc822_message_id: Option<String>,
    pub sent_at: Option<EpochMs>,
    pub size: u64,
    pub subject: String,
    pub thread_id: ThreadId,
    pub to: Vec<String>,
}

redacted_debug!(MessageMetadata {
    message_id,
    thread_id,
    received_at,
    sent_at,
    size
});

/// One copy of a message in the mailbox a batch belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageLocation {
    pub flags: Vec<String>,
    /// The labels this copy gives its message.
    pub label_ids: Vec<LabelId>,
    pub message_id: MessageId,
    pub modseq: Option<ModSeq>,
    pub uid: Uid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxBatch {
    pub locations: Vec<MessageLocation>,
    /// Metadata never overwrites a stored body.
    pub messages: Vec<MessageMetadata>,
    pub path: String,
    pub progress: MailboxProgress,
    pub uid_validity: UidValidity,
}

/// New flags and labels for a copy already cached. An unknown UID is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocationChange {
    pub flags: Vec<String>,
    pub label_ids: Vec<LabelId>,
    pub modseq: Option<ModSeq>,
    pub uid: Uid,
}

/// Which body candidates to give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyCandidateQuery {
    pub limit: u32,
    /// Limits the pass to recent mail.
    pub received_after: Option<EpochMs>,
    pub message_ids: Option<Vec<MessageId>>,
}

/// A message whose body is not cached, with one copy to fetch it from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyCandidate {
    pub mailbox_path: String,
    pub message_id: MessageId,
    pub received_at: EpochMs,
    pub size: u64,
    pub uid: Uid,
    /// The UIDVALIDITY the copy's UID was read under.
    pub uid_validity: UidValidity,
}

#[derive(Clone, PartialEq, Eq)]
pub struct MessageBodies {
    /// The parts could not be read; the message keeps its metadata.
    pub failed: bool,
    pub headers: Vec<MessageHeader>,
    /// A dropped field might have ruled out guessing a code from the body.
    pub headers_truncated: bool,
    pub html: Option<String>,
    pub message_id: MessageId,
    pub structure: Option<MessageStructure>,
    pub text: Option<String>,
}

redacted_debug!(MessageBodies {
    message_id,
    failed,
    headers_truncated,
    structure
});

/// A cached copy of a thread's message, for changes made on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLocation {
    pub flags: Vec<String>,
    pub label_ids: Vec<LabelId>,
    pub mailbox_path: String,
    pub message_id: MessageId,
    pub thread_id: ThreadId,
    pub uid: Uid,
    /// The UIDVALIDITY the copy's UID was read under.
    pub uid_validity: UidValidity,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StoredAttachment {
    pub encoding: Option<String>,
    pub filename: String,
    pub mailbox_path: String,
    pub media_type: String,
    pub section: String,
    pub size: u64,
    pub uid: Uid,
    /// The UIDVALIDITY the copy's UID was read under.
    pub uid_validity: UidValidity,
}

redacted_debug!(StoredAttachment {
    encoding,
    mailbox_path,
    media_type,
    section,
    size,
    uid
});

/// Where one copy of a message was before an action moved it to Trash, Spam or Archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyOrigin {
    pub mailbox_path: String,
    pub message_id: MessageId,
}

/// What is remembered of the copies an action took of one message. Stored with an Undo once the
/// server is asked for it, so its serialized form must stay readable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakenCopies {
    /// The mailbox the action moved them into.
    pub held_in: String,
    /// Where each of them was, one path per copy.
    pub origins: Vec<String>,
}

/// Which conversations a write touched, for the events the UI hears.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadChanges {
    /// Messages this write cached for the first time. From an incremental sync they are new mail;
    /// the skeleton walk drops them, since it caches old mail.
    pub arrived: Vec<MessageId>,
    pub changed: Vec<ThreadId>,
    pub removed: Vec<ThreadId>,
}

// ---------------------------------------------------------------- Message structure

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessagePartKind {
    /// A plain-text rendition left on the server because an HTML sibling says the same thing; the
    /// HTML is what gets shown and indexed.
    Alternative,
    /// Everything else, fetched only when the user opens it.
    Attachment,
    /// A text part shown as the message, fetched with the metadata.
    Body,
    /// A multipart node.
    Container,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartDisposition {
    Attachment,
    Inline,
}

impl PartDisposition {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attachment => "attachment",
            Self::Inline => "inline",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MessagePart {
    pub charset: Option<String>,
    pub content_id: Option<String>,
    pub disposition: Option<PartDisposition>,
    pub encoding: Option<String>,
    pub filename: String,
    pub kind: MessagePartKind,
    pub mime_type: String,
    /// The children of a container; empty for any other part.
    pub parts: Vec<MessagePart>,
    /// The IMAP section to fetch, empty for a multipart root.
    pub section: String,
    pub size: u64,
}

redacted_debug!(MessagePart {
    section,
    kind,
    mime_type,
    encoding,
    disposition,
    size,
    parts
});

/// How a message is put together: what to show and what to offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageStructure {
    pub attachments: Vec<MessagePart>,
    pub bodies: Vec<MessagePart>,
    pub root: MessagePart,
    /// Some of the tree was beyond a limit and was left out or not fetched.
    pub truncated: bool,
}
