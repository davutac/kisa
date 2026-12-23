//! The ways mail work fails. Kept apart because each asks for something else: signing in again,
//! waiting, asking the user, or nothing.

use std::time::Duration;

use crate::ids::AccountId;

/// Every `message` is in Kisa's own fixed words, fit to show the user. What a server or a library
/// said goes to a redacted log where it happened, never in here.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MailError {
    /// The server refused the account's credentials: the user has to sign in again.
    #[error("{message}")]
    Auth {
        account_id: AccountId,
        message: String,
    },

    /// The connection failed or dropped. Worth retrying after a pause.
    #[error("{message}")]
    Connection {
        account_id: AccountId,
        message: String,
    },

    /// The server asked Kisa to slow down.
    #[error("{message}")]
    Throttled {
        account_id: AccountId,
        message: String,
        retry_after: Option<Duration>,
    },

    /// The server refused a command or answered with something unreadable.
    #[error("{message}")]
    Protocol {
        account_id: AccountId,
        message: String,
    },

    /// A mailbox named by the cache no longer exists on the server, or one of that name exists
    /// under another UIDVALIDITY, where the cached UIDs name other mail or none.
    #[error("the mailbox is no longer there")]
    MailboxMissing { account_id: AccountId, path: String },

    /// The server lists none of the mailboxes the account's mail is read from, so nothing of it
    /// can be synced: a Gmail account whose All Mail the user has hidden from mail apps. The
    /// connection works and the cached mail is still the account's, so this is neither a
    /// transport failure nor a mailbox that is gone. `message` says what the user can change.
    #[error("{message}")]
    Hidden {
        account_id: AccountId,
        message: String,
    },

    /// The server refused the message or every recipient: nothing was sent.
    #[error("{message}")]
    SendRejected {
        account_id: AccountId,
        message: String,
    },

    /// The connection ended after the message was handed over and before the server answered, so
    /// it may have been sent. Never retried automatically: the user decides, or the message is
    /// looked for in sent mail.
    #[error("{message}")]
    SendUnknown {
        account_id: AccountId,
        message: String,
    },

    /// The local cache could not be read or written.
    #[error("{message}")]
    Store { message: String },
}

impl MailError {
    /// The account it concerns; `None` for the local cache.
    pub fn account_id(&self) -> Option<&AccountId> {
        match self {
            Self::Auth { account_id, .. }
            | Self::Connection { account_id, .. }
            | Self::Throttled { account_id, .. }
            | Self::Protocol { account_id, .. }
            | Self::MailboxMissing { account_id, .. }
            | Self::Hidden { account_id, .. }
            | Self::SendRejected { account_id, .. }
            | Self::SendUnknown { account_id, .. } => Some(account_id),
            Self::Store { .. } => None,
        }
    }
}
