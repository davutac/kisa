//! Moving copies between folders, and labels where folders are what a label is.

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::{MailboxRole, MessageId};
use crate::mutations::copies::{ActionContext, INBOX_PATH, group_by_mailbox, group_in_order};
use crate::mutations::discard::remember_taken;
use crate::mutations::refresh_mailboxes;
use crate::store::{MailboxRecord, ThreadChanges, ThreadLocation};
use crate::sync::{SyncScope, merge_thread_changes};

/// Moves each group of copies to its destination and removes the copies in `filed`, which are there
/// already, then catches up every mailbox involved, once.
pub(super) async fn move_copies_to(
    scope: &mut SyncScope<'_>,
    by_destination: &[(&str, Vec<&ThreadLocation>)],
    filed: Vec<&ThreadLocation>,
) -> Result<ThreadChanges, MailError> {
    let mut touched = Vec::new();

    for group in group_by_mailbox(filed) {
        scope
            .session
            .expunge(group.path, group.uid_validity, &group.uids)
            .await?;
        touched.push(group.path);
    }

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

/// Moves copies out of the mailboxes `is_source` names to `destination`, then catches up both ends.
pub(super) async fn move_copies(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    targets: Vec<&ThreadLocation>,
    destination: &str,
    is_source: impl Fn(&str) -> bool,
) -> Result<ThreadChanges, MailError> {
    let (filed, targets) = context.split_filed(targets, destination, is_source);

    move_copies_to(scope, &[(destination, targets)], filed).await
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

    let message_ids: Vec<MessageId> = first_copies
        .iter()
        .map(|copy| copy.message_id.clone())
        .collect();
    let groups = group_by_mailbox(first_copies);

    for group in &groups {
        scope
            .session
            .copy(group.path, group.uid_validity, &group.uids, &folder.path)
            .await?;
    }

    let refreshed = refresh_mailboxes(scope, &[&folder.path]).await?;
    let arrived: HashSet<MessageId> = scope
        .store
        .message_locations(&scope.account_id, &message_ids)
        .await?
        .into_iter()
        .filter(|copy| copy.mailbox_path == folder.path)
        .map(|copy| copy.message_id)
        .collect();

    if message_ids.iter().all(|id| arrived.contains(id)) {
        return Ok(refreshed);
    }

    // The server passed over a copy that is no longer where the cache has it.
    let sources: Vec<&str> = groups.iter().map(|group| group.path).collect();
    let caught_up = refresh_mailboxes(scope, &sources).await?;

    Ok(merge_thread_changes([refreshed, caught_up]))
}

/// The mailboxes holding the copies must be caught up: see
/// [`takes_out_of_folder`](super::takes_out_of_folder).
async fn take_out_of_folder(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    folder: &MailboxRecord,
) -> Result<ThreadChanges, MailError> {
    let in_folder: Vec<_> = context
        .locations
        .iter()
        .filter(|copy| copy.mailbox_path == folder.path)
        .collect();
    let archives = |path: &str| context.role_of(path) == MailboxRole::Archive;
    let is_kept = |message_id: &MessageId| {
        let elsewhere = context
            .locations
            .iter()
            .filter(|copy| {
                copy.message_id == *message_id
                    && copy.mailbox_path != folder.path
                    && !context.is_discarded(&copy.mailbox_path)
            })
            .count();
        // Those an earlier attempt filed in Archive stand for copies from the folder.
        let filed = context
            .arrived_since(message_id)
            .iter()
            .filter(|copy| archives(&copy.mailbox_path))
            .count();

        elsewhere > filed
    };
    let (mut redundant, only_copies): (Vec<_>, Vec<_>) = in_folder
        .into_iter()
        .partition(|copy| is_kept(&copy.message_id));

    if only_copies.is_empty() {
        return move_copies_to(scope, &[(&folder.path, Vec::new())], redundant).await;
    }

    // Before anything is deleted: an account without an Archive keeps the label as it is.
    let archive = context.require(scope, MailboxRole::Archive, "Archive")?;
    let (filed, only_copies) =
        context.split_filed(only_copies, &archive.path, |path| path == folder.path);
    redundant.extend(filed);

    move_copies_to(scope, &[(&archive.path, only_copies)], redundant).await
}

/// Generic archive and unarchive move copies between Inbox and Archive. Only Archive's copies come
/// back: a conversation filed only in a folder or Sent has none, and saying so beats reporting a
/// move that never happened.
pub(super) async fn set_folder_inbox(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    let archive = context.require(scope, MailboxRole::Archive, "Archive")?;
    let is_inbox = |path: &str| context.role_of(path) == MailboxRole::Inbox;
    let is_archive = |path: &str| context.role_of(path) == MailboxRole::Archive;

    if !applied {
        let in_inbox: Vec<_> = context.copies_in(MailboxRole::Inbox).collect();

        remember_taken(scope, context, &in_inbox, &archive.path, is_inbox).await;
        return move_copies(scope, context, in_inbox, &archive.path, is_inbox).await;
    }

    let archived = group_in_order(
        context
            .copies_in(MailboxRole::Archive)
            .map(|copy| (copy.message_id.clone(), copy)),
    );

    if archived.is_empty() {
        return Err(scope.refusal("Only archived mail can be moved to the Inbox"));
    }

    let message_ids: Vec<MessageId> = archived.iter().map(|(id, _)| id.clone()).collect();
    let mut targets = Vec::new();

    for (message_id, mut copies) in archived {
        // What was archived comes back, and a copy that was there before stays. Archiving filed its
        // own last.
        if let Some(taken) = context.origins.get(&message_id)
            && taken.held_in == archive.path
        {
            copies.sort_by_key(|copy| std::cmp::Reverse(copy.uid));
            copies.truncate(
                taken
                    .origins
                    .len()
                    .saturating_sub(context.left_since(&message_id, is_archive)),
            );
        }

        targets.extend(copies);
    }

    let changes = move_copies(scope, context, targets, INBOX_PATH, is_archive).await?;
    scope
        .store
        .forget_copy_origins(&scope.account_id, &message_ids)
        .await;

    Ok(changes)
}
