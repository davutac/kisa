//! The cached copies an action works on, and the mailboxes they are in.

use std::collections::HashMap;
use std::hash::Hash;

use crate::errors::MailError;
use crate::ids::{LabelId, MailboxRole, MessageId, SystemLabel, Uid, UidValidity};
use crate::listing::Labelled;
use crate::mutations::saved::KnownCopy;
use crate::store::{DialectKind, MailboxRecord, TakenCopies, ThreadLocation};
use crate::sync::{SyncScope, to_imap_mailbox};

pub(super) const INBOX_PATH: &str = "INBOX";

/// What the cache held when the action began.
pub(super) struct ActionContext {
    /// The copies before the action was first begun, if this is not the first time.
    pub before: Option<Vec<KnownCopy>>,
    pub locations: Vec<ThreadLocation>,
    pub mailboxes: Vec<MailboxRecord>,
    /// Where the copies were that an action to take back moved, as far as that is known.
    pub origins: HashMap<MessageId, TakenCopies>,
}

impl ActionContext {
    /// The mailboxes the copies are in.
    pub fn holding(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = self
            .locations
            .iter()
            .map(|copy| copy.mailbox_path.as_str())
            .collect();
        paths.sort_unstable();
        paths.dedup();

        paths
    }

    pub fn mailbox(&self, path: &str) -> Option<&MailboxRecord> {
        self.mailboxes.iter().find(|mailbox| mailbox.path == path)
    }

    /// The mailbox with a role, or a refusal that names the folder the account lacks.
    pub fn require(
        &self,
        scope: &SyncScope<'_>,
        role: MailboxRole,
        name: &str,
    ) -> Result<&MailboxRecord, MailError> {
        self.mailboxes
            .iter()
            .find(|mailbox| mailbox.role == role && mailbox.selectable)
            .ok_or_else(|| scope.refusal(format!("This account has no {name} folder")))
    }

    pub fn role_of(&self, path: &str) -> MailboxRole {
        self.mailbox(path)
            .map_or(MailboxRole::None, |mailbox| mailbox.role)
    }

    pub fn copies_in(&self, role: MailboxRole) -> impl Iterator<Item = &ThreadLocation> {
        self.locations
            .iter()
            .filter(move |copy| self.role_of(&copy.mailbox_path) == role)
    }

    pub fn copies_outside(&self, role: MailboxRole) -> impl Iterator<Item = &ThreadLocation> {
        self.locations
            .iter()
            .filter(move |copy| self.role_of(&copy.mailbox_path) != role)
    }

    /// Copies in Spam and Trash are on their way to deletion, so they never keep a message.
    pub fn is_discarded(&self, path: &str) -> bool {
        matches!(self.role_of(path), MailboxRole::Junk | MailboxRole::Trash)
    }

    pub fn discarded(&self) -> impl Iterator<Item = &ThreadLocation> {
        self.locations
            .iter()
            .filter(|copy| self.is_discarded(&copy.mailbox_path))
    }

    /// Whether a mailbox holds mail the user wrote.
    pub fn is_own(&self, path: &str) -> bool {
        matches!(self.role_of(path), MailboxRole::Drafts | MailboxRole::Sent)
    }

    /// A mailbox a copy can go back to: still there, and not on its way out.
    pub fn is_restorable(&self, path: &str) -> bool {
        self.mailbox(path).is_some_and(|mailbox| mailbox.selectable) && !self.is_discarded(path)
    }

    /// The cached mailbox a user label stands for, by the dialect's own ids.
    pub fn label_mailbox(
        &self,
        dialect: DialectKind,
        label_id: &LabelId,
    ) -> Option<&MailboxRecord> {
        let mailboxes: Vec<_> = self.mailboxes.iter().map(to_imap_mailbox).collect();
        let label = dialect
            .user_labels(&mailboxes)
            .into_iter()
            .find(|label| label.id == *label_id)?;

        self.mailbox(&label.path)
    }
}

/// The user's own copies: what they sent and their drafts. Spam is a verdict on other people's
/// mail, so these stay in Sent and Drafts, and "Not spam" never moves them into the Inbox.
pub(super) fn is_own_copy(copy: &ThreadLocation) -> bool {
    copy.is_in(SystemLabel::Sent) || copy.is_in(SystemLabel::Draft)
}

/// The copies one command can name: those of one mailbox, under the UIDVALIDITY their UIDs were
/// cached under, which the command carries.
pub(super) struct CopyGroup<'a> {
    pub path: &'a str,
    pub uid_validity: UidValidity,
    pub uids: Vec<Uid>,
}

pub(super) fn group_by_mailbox<'a>(
    copies: impl IntoIterator<Item = &'a ThreadLocation>,
) -> Vec<CopyGroup<'a>> {
    let copies = copies
        .into_iter()
        .map(|copy| ((copy.mailbox_path.as_str(), copy.uid_validity), copy.uid));

    group_in_order(copies)
        .into_iter()
        .map(|((path, uid_validity), uids)| CopyGroup {
            path,
            uid_validity,
            uids,
        })
        .collect()
}

/// Values by key, with the keys in the order they first appear, so commands are sent in the order
/// of the copies they are for.
pub(super) fn group_in_order<K: Clone + Eq + Hash, V>(
    entries: impl IntoIterator<Item = (K, V)>,
) -> Vec<(K, Vec<V>)> {
    let mut groups: Vec<(K, Vec<V>)> = Vec::new();
    let mut positions = HashMap::new();

    for (key, value) in entries {
        let position = *positions.entry(key).or_insert_with_key(|key| {
            groups.push((key.clone(), Vec::new()));
            groups.len() - 1
        });
        groups[position].1.push(value);
    }

    groups
}
