//! The IMAP port.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use kisa_contracts::{EpochMs, MailServer, redacted_debug};
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

use crate::Fut;
use crate::errors::MailError;
use crate::ids::{AccountId, MailboxRole, ModSeq, Uid, UidValidity};

pub type ImapServer = MailServer;

/// Opens authenticated sessions.
pub trait ImapConnector: Send + Sync {
    /// Fails with an error from talking to the server, never `Store` or one about sending.
    fn connect(
        &self,
        request: ImapConnectRequest,
    ) -> Fut<'_, Result<Box<dyn ImapSession>, MailError>>;
}

#[derive(Clone, Debug)]
pub struct ImapConnectRequest {
    pub account_id: AccountId,
    pub auth: ImapAuth,
    pub server: ImapServer,
}

/// An account's sign-in, redacted wherever it travels.
#[derive(Clone, Debug)]
pub enum ImapAuth {
    /// An app password.
    Password {
        user: String,
        password: SecretString,
    },
    /// An OAuth access token, for a provider that takes no passwords (SASL XOAUTH2).
    OAuth {
        user: String,
        access_token: SecretString,
        /// When the token stops working. The server ends the session then, so the connection
        /// closes shortly before.
        expires_at: EpochMs,
    },
}

impl ImapAuth {
    pub fn user(&self) -> &str {
        match self {
            Self::Password { user, .. } | Self::OAuth { user, .. } => user,
        }
    }
}

/// One authenticated IMAP connection. Every call names its mailbox; the session selects it
/// (read-only unless the call changes messages), so callers never manage the selected-mailbox
/// state.
///
/// A UID names a message only under the UIDVALIDITY it was read under: a mailbox deleted and made
/// again, or rebuilt by its server, numbers its mail afresh. So every call that takes or returns
/// UIDs also takes the UIDVALIDITY the caller knows the mailbox under. When the mailbox the server
/// has under that name carries another, the call sends nothing and fails with
/// [`MailError::MailboxMissing`]: the mailbox the caller means is gone.
///
/// Dropping a call's future in the middle of a command leaves the connection unusable, which
/// [`is_usable`](ImapSession::is_usable) reports. Every failure is a transport error.
pub trait ImapSession: Send {
    /// As the server advertises them, in upper case.
    fn capabilities(&self) -> &HashSet<String>;

    /// False once the connection is lost or a call was abandoned halfway. Such a session is closed
    /// and replaced, never used again.
    fn is_usable(&self) -> bool;

    /// Stores a message in a mailbox (APPEND), as a client files sent mail.
    fn append<'a>(
        &'a mut self,
        path: &'a str,
        message: &'a [u8],
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>>;

    /// Copies messages into another mailbox (UID COPY).
    fn copy<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>>;

    fn create_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>>;

    fn delete_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>>;

    /// Marks messages deleted and expunges exactly those UIDs where possible.
    fn expunge<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
    ) -> Fut<'a, Result<(), MailError>>;

    /// `changed_since` limits the answer to messages changed after that mod-sequence.
    fn fetch<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        selection: &'a UidSelection,
        fields: &'a FetchFields,
        changed_since: Option<ModSeq>,
    ) -> Fut<'a, Result<Vec<FetchedMessage>, MailError>>;

    /// One section of one message, still transfer-encoded; `None` if it is gone.
    fn fetch_section<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uid: Uid,
        section: &'a str,
        max_bytes: u64,
    ) -> Fut<'a, Result<Option<Vec<u8>>, MailError>>;

    /// Whether any message of the mailbox matches. It names no message, so it takes no
    /// UIDVALIDITY: for asking whether mail is there at all.
    fn has_message<'a>(
        &'a mut self,
        path: &'a str,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<bool, MailError>>;

    fn list_mailboxes(&mut self) -> Fut<'_, Result<Vec<ImapMailbox>, MailError>>;

    /// Moves messages to another mailbox (UID MOVE, or copy and expunge).
    fn move_messages<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>>;

    fn rename_mailbox<'a>(
        &'a mut self,
        path: &'a str,
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>>;

    /// UIDs of the matching messages, in ascending order.
    fn search<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<Vec<Uid>, MailError>>;

    /// Adds or removes Gmail labels (STORE ±X-GM-LABELS).
    fn set_gmail_labels<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        labels: &'a [String],
    ) -> Fut<'a, Result<(), MailError>>;

    /// Adds or removes flags (STORE ±FLAGS.SILENT); opens the mailbox read-write.
    fn set_flags<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>>;

    fn status<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<MailboxState, MailError>>;

    /// Waits in a mailbox until the server reports anything there (IDLE): mail arriving or
    /// leaving, or a flag changing.
    fn watch<'a>(
        &'a mut self,
        path: &'a str,
        options: WatchOptions,
    ) -> Fut<'a, Result<WatchOutcome, MailError>>;

    /// Signs out if the connection still works, and closes it.
    fn close(self: Box<Self>) -> Fut<'static, ()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreOperation {
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImapMailbox {
    /// Empty when the server has no hierarchy.
    pub delimiter: String,
    pub flags: Vec<String>,
    pub path: String,
    pub role: MailboxRole,
    pub selectable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxState {
    /// Absent when the server does not keep mod-sequences (no CONDSTORE).
    pub highest_modseq: Option<ModSeq>,
    pub messages: u32,
    pub path: String,
    pub uid_next: Uid,
    pub uid_validity: UidValidity,
    /// Messages without `\Seen`, where the server says.
    pub unseen: Option<u32>,
}

/// How a wait in a mailbox ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchOutcome {
    /// Mail arrived.
    Arrived,
    /// Something else changed: mail left, or a flag was set or cleared.
    Changed,
    /// Nothing was reported.
    Quiet,
}

#[derive(Clone, Debug)]
pub struct WatchOptions {
    /// The wait ends as `Quiet` after this long without a report.
    pub max: Duration,
    /// Cancelled to end the wait early, as `Quiet`, with the connection ready for its next
    /// command. Dropping the call instead abandons the connection, as for any other call.
    pub stop: CancellationToken,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct EnvelopeAddress {
    pub address: Option<String>,
    pub name: Option<String>,
}

redacted_debug!(EnvelopeAddress {});

/// The decoded `ENVELOPE` of a message.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MessageEnvelope {
    pub bcc: Vec<EnvelopeAddress>,
    pub cc: Vec<EnvelopeAddress>,
    /// The `Date` header, when it parses.
    pub date: Option<EpochMs>,
    pub from: Vec<EnvelopeAddress>,
    pub in_reply_to: Option<String>,
    pub message_id: Option<String>,
    pub reply_to: Vec<EnvelopeAddress>,
    pub sender: Vec<EnvelopeAddress>,
    pub subject: Option<String>,
    pub to: Vec<EnvelopeAddress>,
}

redacted_debug!(MessageEnvelope {
    date,
    in_reply_to,
    message_id
});

/// A message's MIME tree as an IMAP `BODYSTRUCTURE` describes it: the structural subset, with
/// IMAP's dotted section numbers. The root of a multipart message has none.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct BodyStructureNode {
    pub child_nodes: Vec<BodyStructureNode>,
    pub disposition: Option<String>,
    /// Names in lower case.
    pub disposition_parameters: BTreeMap<String, String>,
    pub encoding: Option<String>,
    pub id: Option<String>,
    /// Names in lower case.
    pub parameters: BTreeMap<String, String>,
    pub part: Option<String>,
    pub size: Option<u64>,
    /// `type/subtype`.
    pub mime_type: String,
}

redacted_debug!(BodyStructureNode {
    part,
    mime_type,
    encoding,
    disposition,
    size,
    child_nodes
});

/// What a fetch answered for one message. A field that was not asked for, or that the server left
/// out, is absent.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FetchedMessage {
    pub envelope: Option<MessageEnvelope>,
    pub flags: Vec<String>,
    pub gmail_labels: Option<Vec<String>>,
    /// `X-GM-MSGID` as a decimal string.
    pub gmail_message_id: Option<String>,
    /// `X-GM-THRID` as a decimal string.
    pub gmail_thread_id: Option<String>,
    /// The requested header block, raw.
    pub headers: Option<Vec<u8>>,
    pub internal_date: Option<EpochMs>,
    pub modseq: Option<ModSeq>,
    /// Requested body sections by number, still in their transfer encoding.
    pub sections: Option<BTreeMap<String, Vec<u8>>>,
    pub size: Option<u64>,
    pub structure: Option<BodyStructureNode>,
    pub uid: Uid,
}

redacted_debug!(FetchedMessage {
    uid,
    flags,
    gmail_message_id,
    gmail_thread_id,
    internal_date,
    modseq,
    size,
});

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HeaderFields {
    #[default]
    None,
    All,
    Named(Vec<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FetchFields {
    pub envelope: bool,
    pub flags: bool,
    /// `X-GM-MSGID`, `X-GM-THRID` and `X-GM-LABELS`.
    pub gmail: bool,
    pub headers: HeaderFields,
    pub internal_date: bool,
    pub sections: Vec<String>,
    pub size: bool,
    pub structure: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UidSelection {
    /// Both ends included; without `to`, up to the newest message.
    Range {
        from: Uid,
        to: Option<Uid>,
    },
    Uids(Vec<Uid>),
}

#[derive(Clone, PartialEq, Eq)]
pub enum MailboxSearch {
    All,
    GmailMessage {
        message_id: String,
    },
    /// Gmail's own search syntax.
    GmailRaw {
        query: String,
    },
    GmailThread {
        thread_id: String,
    },
    Header {
        name: String,
        value: String,
    },
    Text {
        text: String,
    },
    UidRange {
        from: Uid,
        to: Uid,
    },
}

impl std::fmt::Debug for MailboxSearch {
    /// Names the kind only: the rest is what the user typed or a message says.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::All => "All",
            Self::GmailMessage { .. } => "GmailMessage(..)",
            Self::GmailRaw { .. } => "GmailRaw(..)",
            Self::GmailThread { .. } => "GmailThread(..)",
            Self::Header { .. } => "Header(..)",
            Self::Text { .. } => "Text(..)",
            Self::UidRange { .. } => "UidRange(..)",
        })
    }
}
