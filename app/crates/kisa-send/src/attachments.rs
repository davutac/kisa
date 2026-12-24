//! Files a message carries: which ones a window may attach, Kisa's own copies of them, and
//! reading them to send.
//!
//! Everything here reads and writes files, so run it where blocking is allowed.

mod authorizations;
mod files;
mod inline_ids;
mod owned;

use kisa_contracts::UserError;

pub use authorizations::OutgoingAttachments;
pub(crate) use files::exceeds_limit;
pub use files::load_all;
pub use inline_ids::recover_inline_content_ids;
pub use owned::{Adoption, OwnedAttachments};

/// Why a file cannot be attached or sent.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum AttachmentError {
    /// It broke a rule, or is no longer the file the user chose. The words are for the user, and
    /// can name the file.
    #[error("the attachment was refused")]
    Refused(UserError),
    #[error("the attachment no longer exists")]
    Missing,
    #[error("the attachment could not be read or stored")]
    Unavailable,
}

/// Leaves out the words, which can hold a file name.
impl std::fmt::Debug for AttachmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl AttachmentError {
    /// What to tell the user, in the caller's words where this has none.
    pub fn into_user_error(self, otherwise: &'static str) -> UserError {
        match self {
            Self::Refused(message) => message,
            Self::Missing | Self::Unavailable => otherwise.into(),
        }
    }

    fn refused(message: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        Self::Refused(UserError::new(message))
    }
}
