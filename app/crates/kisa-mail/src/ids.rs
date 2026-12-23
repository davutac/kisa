//! Ids, labels and mailbox roles.

use kisa_contracts::named_enum;

pub use kisa_contracts::{AccountId, LabelId, MessageId, ThreadId};

/// A message's number in a mailbox, meaningful only under the [`UidValidity`] it was read under.
pub type Uid = u32;

/// Names one numbering of a mailbox's messages. The server changes it when it numbers afresh.
pub type UidValidity = u64;

/// A mailbox's change counter (RFC 7162), up to 63 bits.
pub type ModSeq = u64;

named_enum! {
    /// Label ids every provider shares.
    pub enum SystemLabel {
        Draft = "DRAFT",
        Important = "IMPORTANT",
        Inbox = "INBOX",
        Sent = "SENT",
        Spam = "SPAM",
        Starred = "STARRED",
        Trash = "TRASH",
        Unread = "UNREAD",
    }
}

impl From<SystemLabel> for LabelId {
    fn from(label: SystemLabel) -> Self {
        Self::new(label.as_str()).expect("system label ids are not empty")
    }
}

impl PartialEq<SystemLabel> for LabelId {
    fn eq(&self, other: &SystemLabel) -> bool {
        self.as_str() == other.as_str()
    }
}

/// User labels are prefixed so a Gmail label or folder can never be mistaken for a system label,
/// whatever the user named it.
pub const USER_LABEL_PREFIX: &str = "u:";

pub fn user_label_id(path: &str) -> LabelId {
    LabelId::new(format!("{USER_LABEL_PREFIX}{path}")).expect("the prefix is not empty")
}

/// The path a user label's id was made from; `None` for any other id.
pub fn user_label_path(label_id: &str) -> Option<&str> {
    label_id.strip_prefix(USER_LABEL_PREFIX)
}

named_enum! {
    /// What a mailbox is for, from its special-use attribute (RFC 6154) or, for `INBOX`, its
    /// name. `None` is an ordinary folder, which becomes a user label under the generic dialect.
    pub enum MailboxRole {
        All = "all",
        Archive = "archive",
        Drafts = "drafts",
        Flagged = "flagged",
        Important = "important",
        Inbox = "inbox",
        Junk = "junk",
        None = "none",
        Sent = "sent",
        Trash = "trash",
    }
}

impl MailboxRole {
    pub fn of(path: &str, special_use: Option<&str>) -> Self {
        if path.eq_ignore_ascii_case("INBOX") {
            return Self::Inbox;
        }

        special_use
            .and_then(|attribute| attribute.strip_prefix('\\'))
            .and_then(|name| match Self::parse(&name.to_ascii_lowercase()) {
                Some(Self::None) => None,
                role => role,
            })
            .unwrap_or(Self::None)
    }
}
