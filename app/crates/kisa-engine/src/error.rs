use kisa_contracts::{MAX_BULK_THREADS, UserError, fallback};
use kisa_db::StoreError;
use kisa_mail::MailError;
use kisa_store::sql::to_mail_error;

use crate::supervisor::WorkEnded;

/// Why the engine did not do what it was asked. Every message is in Kisa's own words.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("This account is not connected")]
    NotConnected,
    /// The account's work is suspended, or was while this ran.
    #[error("This account is being disconnected")]
    Disconnecting,
    #[error("This conversation is no longer available")]
    ConversationGone,
    #[error("Select between 1 and {MAX_BULK_THREADS} conversations")]
    SelectionSize,
    #[error("One-time code is unavailable")]
    CodeUnavailable,
    #[error("{}", fallback::COPY_ONE_TIME_CODE)]
    CodeNotCopied,
    /// The mail to change is in a mailbox that is being read anew.
    #[error("This mail is not available yet")]
    NotFoundYet,
    #[error("Could not remove the account's mail")]
    MailNotRemoved,
    #[error(transparent)]
    Mail(#[from] MailError),
    /// The work panicked.
    #[error("the work ended unexpectedly")]
    Unforeseen,
}

impl EngineError {
    /// What to tell the user: the failure's own words, or `fallback` where it has none for them.
    pub fn to_user_error(&self, fallback: &'static str) -> UserError {
        match self {
            Self::Unforeseen | Self::Mail(MailError::MailboxMissing { .. }) => fallback.into(),
            _ => UserError::new(self.to_string()),
        }
    }
}

impl From<StoreError> for EngineError {
    fn from(error: StoreError) -> Self {
        Self::Mail(to_mail_error(error))
    }
}

impl From<WorkEnded> for EngineError {
    fn from(ended: WorkEnded) -> Self {
        match ended {
            WorkEnded::Suspended => Self::Disconnecting,
            WorkEnded::Panicked => Self::Unforeseen,
        }
    }
}
