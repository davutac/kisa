//! What differs between providers: which mailboxes to read, and how a server's messages map to
//! Kisa's message, thread and label ids. See `docs/architecture/mail-engine.md`.
//!
//! `DialectKind` and `UserLabel` are in [`store`](crate::store), which keeps them.

mod generic;
mod gmail;

pub use gmail::ALL_MAIL_HIDDEN as GMAIL_ALL_MAIL_HIDDEN;

use crate::ids::{LabelId, MessageId, SystemLabel, ThreadId};
use crate::session::{FetchFields, FetchedMessage, ImapMailbox};
pub use crate::store::{DialectKind, UserLabel};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageIdentity {
    pub message_id: MessageId,
    pub thread_id: ThreadId,
}

/// The provider-specific part of the engine.
impl DialectKind {
    /// `None` when the server sent too little to identify the message.
    pub fn identify(self, message: &FetchedMessage) -> Option<MessageIdentity> {
        match self {
            Self::Generic => generic::identify(message),
            Self::Gmail => gmail::identify(message),
        }
    }

    /// The labels one copy of a message contributes to it, each once.
    pub fn location_labels(self, message: &FetchedMessage, mailbox: &ImapMailbox) -> Vec<LabelId> {
        let mut labels = flag_labels(&message.flags);

        match self {
            Self::Generic => labels.extend(generic::folder_label(mailbox)),
            Self::Gmail => labels.extend(gmail::copy_labels(message, mailbox)),
        }

        unique(labels)
    }

    /// What the skeleton asks for: enough to list, thread and label a message.
    pub fn skeleton_fields(self) -> FetchFields {
        match self {
            Self::Generic => generic::skeleton_fields(),
            Self::Gmail => gmail::skeleton_fields(),
        }
    }

    /// The mailboxes the engine reads.
    pub fn synced_mailboxes(self, mailboxes: &[ImapMailbox]) -> Vec<&ImapMailbox> {
        mailboxes
            .iter()
            .filter(|mailbox| {
                mailbox.selectable
                    && match self {
                        Self::Generic => !generic::is_view(mailbox.role),
                        Self::Gmail => gmail::is_synced(mailbox.role),
                    }
            })
            .collect()
    }

    /// Why the account's mail cannot be read from the mailboxes its server lists, in fixed words
    /// for the user, or `None` when it can. Always so for the generic dialect, which reads every
    /// folder: no one folder's absence hides its account.
    pub fn unreadable(self, mailboxes: &[ImapMailbox]) -> Option<&'static str> {
        match self {
            Self::Generic => None,
            Self::Gmail => gmail::unreadable(mailboxes),
        }
    }

    pub fn user_labels(self, mailboxes: &[ImapMailbox]) -> Vec<UserLabel> {
        match self {
            Self::Generic => generic::user_labels(mailboxes),
            Self::Gmail => gmail::user_labels(mailboxes),
        }
    }
}

fn flag_labels(flags: &[String]) -> Vec<LabelId> {
    let has = |name: &str| flags.iter().any(|flag| flag.eq_ignore_ascii_case(name));

    [
        (!has("\\Seen"), SystemLabel::Unread),
        (has("\\Flagged"), SystemLabel::Starred),
        (has("\\Draft"), SystemLabel::Draft),
    ]
    .into_iter()
    .filter(|(applies, _)| *applies)
    .map(|(_, label)| label.into())
    .collect()
}

/// Each label once, where it is first given. A copy has a handful at most.
pub(crate) fn unique(labels: Vec<LabelId>) -> Vec<LabelId> {
    let mut unique = Vec::with_capacity(labels.len());

    for label in labels {
        if !unique.contains(&label) {
            unique.push(label);
        }
    }

    unique
}
