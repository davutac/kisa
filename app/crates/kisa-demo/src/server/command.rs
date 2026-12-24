//! What a client asks of a server, and the ways that can go wrong.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use kisa_mail::ids::{ModSeq, Uid};
use kisa_mail::session::{FetchFields, ImapAuth, MailboxSearch, StoreOperation, UidSelection};
use kisa_mail::smtp::SmtpEnvelope;

/// One command, as the hooks see it before it is carried out and as
/// [`commands`](super::MemoryServer::commands) lists it afterwards.
///
/// It prints as one line, such as `move INBOX -> Trash`, without credentials or message content.
#[derive(Clone)]
pub enum Command {
    /// A new IMAP connection, or the sign-in that precedes sending.
    SignIn {
        auth: ImapAuth,
        service: Service,
    },
    SignOut,
    Append {
        path: String,
        flags: Vec<String>,
        message: Arc<[u8]>,
    },
    Copy {
        path: String,
        uids: Vec<Uid>,
        destination: String,
    },
    Create {
        path: String,
    },
    Delete {
        path: String,
    },
    Expunge {
        path: String,
        uids: Vec<Uid>,
    },
    Fetch {
        path: String,
        selection: UidSelection,
        fields: FetchFields,
        changed_since: Option<ModSeq>,
    },
    FetchSection {
        path: String,
        uid: Uid,
        section: String,
    },
    HasMessage {
        path: String,
        search: MailboxSearch,
    },
    List,
    Move {
        path: String,
        uids: Vec<Uid>,
        destination: String,
    },
    Rename {
        path: String,
        destination: String,
    },
    Search {
        path: String,
        search: MailboxSearch,
    },
    Send {
        envelope: SmtpEnvelope,
        message: Arc<[u8]>,
    },
    SetFlags {
        path: String,
        uids: Vec<Uid>,
        operation: StoreOperation,
        flags: Vec<String>,
    },
    SetGmailLabels {
        path: String,
        uids: Vec<Uid>,
        operation: StoreOperation,
        labels: Vec<String>,
    },
    Status {
        path: String,
    },
    Watch {
        path: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Imap,
    Smtp,
}

impl Command {
    /// The mailbox it names; for a copy or a move, the one mail is taken from.
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::SignIn { .. } | Self::SignOut | Self::List | Self::Send { .. } => None,
            Self::Append { path, .. }
            | Self::Copy { path, .. }
            | Self::Create { path }
            | Self::Delete { path }
            | Self::Expunge { path, .. }
            | Self::Fetch { path, .. }
            | Self::FetchSection { path, .. }
            | Self::HasMessage { path, .. }
            | Self::Move { path, .. }
            | Self::Rename { path, .. }
            | Self::Search { path, .. }
            | Self::SetFlags { path, .. }
            | Self::SetGmailLabels { path, .. }
            | Self::Status { path }
            | Self::Watch { path } => Some(path),
        }
    }

    /// Whether it reads messages: a fetch or a search.
    pub fn is_read(&self) -> bool {
        matches!(
            self,
            Self::Fetch { .. }
                | Self::FetchSection { .. }
                | Self::HasMessage { .. }
                | Self::Search { .. }
        )
    }

    /// Whether it changes messages or mailboxes.
    pub fn is_change(&self) -> bool {
        matches!(
            self,
            Self::Append { .. }
                | Self::Copy { .. }
                | Self::Create { .. }
                | Self::Delete { .. }
                | Self::Expunge { .. }
                | Self::Move { .. }
                | Self::Rename { .. }
                | Self::SetFlags { .. }
                | Self::SetGmailLabels { .. }
        )
    }

    /// The messages it is carried out on one by one, for a command that changes several.
    pub(super) fn uids(&self) -> &[Uid] {
        match self {
            Self::Copy { uids, .. }
            | Self::Expunge { uids, .. }
            | Self::Move { uids, .. }
            | Self::SetFlags { uids, .. }
            | Self::SetGmailLabels { uids, .. } => uids,
            _ => &[],
        }
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignIn { service, .. } => write!(f, "sign in {service:?}"),
            Self::SignOut => f.write_str("sign out"),
            Self::Append { path, .. } => write!(f, "append {path}"),
            Self::Copy {
                path, destination, ..
            } => write!(f, "copy {path} -> {destination}"),
            Self::Create { path } => write!(f, "create {path}"),
            Self::Delete { path } => write!(f, "delete {path}"),
            Self::Expunge { path, .. } => write!(f, "expunge {path}"),
            Self::Fetch { path, .. } => write!(f, "fetch {path}"),
            Self::FetchSection { path, uid, section } => {
                write!(f, "section {path} {uid} {section}")
            }
            Self::HasMessage { path, search } | Self::Search { path, search } => {
                write!(f, "search {path} {}", search_kind(search))
            }
            Self::List => f.write_str("list"),
            Self::Move {
                path, destination, ..
            } => write!(f, "move {path} -> {destination}"),
            Self::Rename { path, destination } => write!(f, "rename {path} -> {destination}"),
            Self::Send { .. } => f.write_str("send"),
            Self::SetFlags {
                path,
                operation,
                flags,
                ..
            } => {
                write!(f, "store {path} {} {}", verb(*operation), flags.join(" "))
            }
            Self::SetGmailLabels {
                path,
                operation,
                labels,
                ..
            } => {
                write!(f, "label {path} {} {}", verb(*operation), labels.join(" "))
            }
            Self::Status { path } => write!(f, "status {path}"),
            Self::Watch { path } => write!(f, "watch {path}"),
        }
    }
}

impl fmt::Debug for Command {
    /// The line it prints as: the rest is mail and credentials.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Command({self})")
    }
}

const fn verb(operation: StoreOperation) -> &'static str {
    match operation {
        StoreOperation::Add => "add",
        StoreOperation::Remove => "remove",
    }
}

const fn search_kind(search: &MailboxSearch) -> &'static str {
    match search {
        MailboxSearch::All => "all",
        MailboxSearch::GmailMessage { .. } => "gmailMessage",
        MailboxSearch::GmailRaw { .. } => "gmailRaw",
        MailboxSearch::GmailThread { .. } => "gmailThread",
        MailboxSearch::Header { .. } => "header",
        MailboxSearch::Text { .. } => "text",
        MailboxSearch::UidRange { .. } => "uidRange",
    }
}

/// How a command fails, for [`fail_commands`](super::MemoryServer::fail_commands).
///
/// After any of the `Dropped` ones, and after `AnswerLost`, the connection is gone and the client
/// has to open another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The connection is lost before the server acts.
    Dropped,
    /// The connection is lost partway: a command naming several messages is carried out on the
    /// first this many. A message being sent was handed over and not accepted, so it is not
    /// delivered and the client cannot know that.
    DroppedAfter(usize),
    /// The server does all of it, and the connection is lost before it says so.
    AnswerLost,
    /// The mailbox will not open, though the server lists it.
    MailboxMissing,
    /// The server answers `NO`, or `550` to a message.
    Refused,
    /// The server no longer takes the account's credentials.
    SignInRefused,
    /// The server asks the client to slow down.
    Throttled { retry_after: Option<Duration> },
}
