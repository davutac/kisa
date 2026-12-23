//! Moving copies between folders, and labels where folders are what a label is.

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::{MailboxRole, MessageId, ThreadId};
use crate::mutations::copies::{ActionContext, INBOX_PATH, group_by_mailbox};
use crate::mutations::refresh_mailboxes;
use crate::store::{MailboxRecord, ThreadChanges, ThreadLocation};
use crate::sync::{SyncScope, merge_thread_changes};

/// Moves each group of copies to its destination, then catches up every mailbox involved, once.
pub(super) async fn move_copies_to(
    scope: &mut SyncScope<'_>,
    by_destination: &[(&str, Vec<&ThreadLocation>)],
) -> Result<ThreadChanges, MailError> {
    let mut touched = Vec::new();

    for (destination, targets) in by_destination {
        let outside = targets
            .iter()
            .copied()
            .filter(|copy| copy.mailbox_path != *destination);

        for group in group_by_mailbox(outside) {
            scope
                .session
                .move_messages(group.path, group.uid_validity, &group.uids, destination)
                .await?;
            touched.push(group.path);
        }

        touched.push(destination);
    }

    refresh_mailboxes(scope, &touched).await
}

/// Moves copies to `destination`, then catches up both ends.
pub(super) async fn move_copies(
    scope: &mut SyncScope<'_>,
    targets: Vec<&ThreadLocation>,
    destination: &str,
) -> Result<ThreadChanges, MailError> {
    move_copies_to(scope, &[(destination, targets)]).await
}

/// Folders hold the copies a label stands for. Adding a label copies the message there. Removing
/// one deletes the folder's copy only when a live copy remains elsewhere, and otherwise moves the
/// message to Archive so it is never lost.
pub(super) async fn set_folder_label(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    folder: &MailboxRecord,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    if applied {
        file_in_folder(scope, context, folder).await
    } else {
        take_out_of_folder(scope, context, folder).await
    }
}

async fn file_in_folder(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    folder: &MailboxRecord,
) -> Result<ThreadChanges, MailError> {
    let mut filed: HashSet<&MessageId> = context
        .locations
        .iter()
        .filter(|copy| copy.mailbox_path == folder.path)
        .map(|copy| &copy.message_id)
        .collect();
    // One copy of each message. A copy in Trash or Spam is never the one filed: that would bring a
    // discarded message back, in a conversation that has other mail.
    let first_copies: Vec<_> = context
        .locations
        .iter()
        .filter(|copy| !context.is_discarded(&copy.mailbox_path) && filed.insert(&copy.message_id))
        .collect();

    for group in group_by_mailbox(first_copies) {
        scope
            .session
            .copy(group.path, group.uid_validity, &group.uids, &folder.path)
            .await?;
    }

    refresh_mailboxes(scope, &[&folder.path]).await
}

async fn take_out_of_folder(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    folder: &MailboxRecord,
) -> Result<ThreadChanges, MailError> {
    // Whether another copy survives decides between deleting and archiving, so the mailboxes
    // holding the copies are caught up first.
    let holding: Vec<&str> = context
        .locations
        .iter()
        .map(|copy| copy.mailbox_path.as_str())
        .collect();
    let caught_up = refresh_mailboxes(scope, &holding).await?;

    let thread_ids: HashSet<&ThreadId> = context
        .locations
        .iter()
        .map(|copy| &copy.thread_id)
        .collect();
    let thread_ids: Vec<ThreadId> = thread_ids.into_iter().cloned().collect();
    let locations = scope
        .store
        .thread_locations(&scope.account_id, &thread_ids)
        .await?;

    let (in_folder, elsewhere): (Vec<_>, Vec<_>) = locations
        .iter()
        .partition(|copy| copy.mailbox_path == folder.path);
    let kept: HashSet<&MessageId> = elsewhere
        .into_iter()
        .filter(|copy| !context.is_discarded(&copy.mailbox_path))
        .map(|copy| &copy.message_id)
        .collect();
    let (redundant, only_copies): (Vec<_>, Vec<_>) = in_folder
        .into_iter()
        .partition(|copy| kept.contains(&copy.message_id));

    // Before anything is deleted: an account without an Archive keeps the label as it is.
    let archive = if only_copies.is_empty() {
        None
    } else {
        Some(context.require(scope, MailboxRole::Archive, "Archive")?)
    };
    let mut touched = vec![folder.path.as_str()];

    for group in group_by_mailbox(redundant) {
        scope
            .session
            .expunge(group.path, group.uid_validity, &group.uids)
            .await?;
    }

    if let Some(archive) = archive {
        for group in group_by_mailbox(only_copies) {
            scope
                .session
                .move_messages(group.path, group.uid_validity, &group.uids, &archive.path)
                .await?;
        }

        touched.push(&archive.path);
    }

    let refreshed = refresh_mailboxes(scope, &touched).await?;

    Ok(merge_thread_changes([caught_up, refreshed]))
}

/// Generic archive and unarchive move copies between Inbox and Archive. Only Archive's copies come
/// back: a conversation filed only in a folder or Sent has none, and saying so beats reporting a
/// move that never happened.
pub(super) async fn set_folder_inbox(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    if !applied {
        let archive = context.require(scope, MailboxRole::Archive, "Archive")?;
        let in_inbox = context.copies_in(MailboxRole::Inbox).collect();

        return move_copies(scope, in_inbox, &archive.path).await;
    }

    let archived: Vec<_> = context.copies_in(MailboxRole::Archive).collect();

    if archived.is_empty() {
        return Err(scope.refusal("Only archived mail can be moved to the Inbox"));
    }

    move_copies(scope, archived, INBOX_PATH).await
}
