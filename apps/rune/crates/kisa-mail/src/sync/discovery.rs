//! Reading the server's mailbox list.

use std::cmp::Ordering;
use std::collections::HashSet;

use kisa_text::collate::locale_compare;

use crate::errors::MailError;
use crate::ids::{LabelId, MailboxRole};
use crate::session::ImapMailbox;
use crate::store::{DialectKind, MailboxRecord, ThreadChanges, UserLabel};
use crate::sync::{SyncScope, merge_thread_changes, start_relabel};

/// What reading the mailbox list found and saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub changes: ThreadChanges,
    /// The server's user labels differ from the cached ones, as when another client added,
    /// renamed or deleted a folder, so the label catalog can be announced again.
    pub labels_changed: bool,
    /// The mailboxes to read, in the order to read them.
    pub mailboxes: Vec<ImapMailbox>,
}

/// Inbox and All Mail first, Spam and Trash last.
pub fn by_mailbox_priority(left: (MailboxRole, &str), right: (MailboxRole, &str)) -> Ordering {
    priority(left.0)
        .cmp(&priority(right.0))
        .then_with(|| locale_compare(left.1, right.1))
}

const fn priority(role: MailboxRole) -> u8 {
    match role {
        MailboxRole::All | MailboxRole::Inbox => 0,
        MailboxRole::Sent => 1,
        MailboxRole::Drafts => 2,
        MailboxRole::Archive | MailboxRole::None => 3,
        MailboxRole::Flagged | MailboxRole::Important => 4,
        MailboxRole::Junk => 5,
        MailboxRole::Trash => 6,
    }
}

pub fn to_imap_mailbox(record: &MailboxRecord) -> ImapMailbox {
    ImapMailbox {
        delimiter: record.delimiter.clone(),
        flags: Vec::new(),
        path: record.path.clone(),
        role: record.role,
        selectable: record.selectable,
    }
}

/// User labels in `next` and not in `previous`, by id.
fn labels_missing_from(previous: &[UserLabel], next: &[UserLabel]) -> Vec<LabelId> {
    let known: HashSet<&LabelId> = previous.iter().map(|label| &label.id).collect();

    next.iter()
        .filter(|label| !known.contains(&label.id))
        .map(|label| label.id.clone())
        .collect()
}

/// Saves the server's mailbox list.
///
/// A list the dialect cannot read the account's mail from is not saved: see
/// [`DialectKind::unreadable`]. The cache stays as it is, and the failure says what the user can
/// change.
///
/// Gmail does not report a label renamed or deleted elsewhere as a change to its messages. A label
/// gone from the list is taken off cached copies at once; when labels also appeared, as a rename
/// looks, the synced mailboxes' labels are read again by [`relabel_step`](super::relabel_step).
/// Both happen before the catalog is saved, so a pass cut short finds the same difference and
/// repeats them.
pub async fn discover_mailboxes(scope: &mut SyncScope<'_>) -> Result<Discovery, MailError> {
    let store = scope.store;
    let mut cached = store.get_mailboxes(&scope.account_id).await?;
    let listed = scope.session.list_mailboxes().await?;

    // Before anything is saved: a list without the mailbox the account's mail is read from says
    // the mail is hidden, not gone. Saved, it would drop that mailbox with every copy cached from
    // it.
    if let Some(hidden) = scope.dialect.unreadable(&listed) {
        return Err(MailError::Hidden {
            account_id: scope.account_id.clone(),
            message: hidden.to_owned(),
        });
    }

    let mut mailboxes: Vec<ImapMailbox> = scope
        .dialect
        .synced_mailboxes(&listed)
        .into_iter()
        .cloned()
        .collect();
    let synced: HashSet<&str> = mailboxes
        .iter()
        .map(|mailbox| mailbox.path.as_str())
        .collect();
    let records = listed
        .iter()
        .map(|mailbox| to_new_record(mailbox, synced.contains(mailbox.path.as_str())))
        .collect();

    let cached_mailboxes: Vec<ImapMailbox> = cached.iter().map(to_imap_mailbox).collect();
    let cached_labels = scope.dialect.user_labels(&cached_mailboxes);
    let listed_labels = scope.dialect.user_labels(&listed);
    let added = labels_missing_from(&cached_labels, &listed_labels);
    let removed = labels_missing_from(&listed_labels, &cached_labels);
    let mut results = Vec::new();

    if scope.dialect == DialectKind::Gmail {
        for label_id in &removed {
            results.push(store.remove_label(&scope.account_id, label_id).await?);
        }

        if !removed.is_empty() && !added.is_empty() {
            cached.retain(|record| synced.contains(record.path.as_str()));
            start_relabel(store, &scope.account_id, &cached).await?;
        }
    }

    results.push(
        store
            .replace_mailboxes(&scope.account_id, records, listed_labels)
            .await?,
    );
    mailboxes.sort_by(|left, right| {
        by_mailbox_priority((left.role, &left.path), (right.role, &right.path))
    });

    Ok(Discovery {
        changes: merge_thread_changes(results),
        labels_changed: !added.is_empty() || !removed.is_empty(),
        mailboxes,
    })
}

/// A listed mailbox. The store keeps the progress it has for one it already knows.
fn to_new_record(mailbox: &ImapMailbox, synced: bool) -> MailboxRecord {
    MailboxRecord {
        delimiter: mailbox.delimiter.clone(),
        flag_cursor: None,
        highest_modseq: None,
        label_cursor: None,
        message_count: None,
        path: mailbox.path.clone(),
        role: mailbox.role,
        selectable: mailbox.selectable,
        skeleton_floor: None,
        synced,
        uid_next: None,
        uid_validity: None,
    }
}
