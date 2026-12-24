//! Into Trash and Spam, back out of them, and gone for good.

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::{MailboxRole, MessageId};
use crate::mutations::copies::{
    ActionContext, INBOX_PATH, group_by_mailbox, group_in_order, is_own_copy,
};
use crate::mutations::folders::{move_copies, move_copies_to};
use crate::mutations::refresh_mailboxes;
use crate::store::{CopyOrigin, DialectKind, ThreadChanges, ThreadLocation};
use crate::sync::{SyncScope, merge_thread_changes};

pub(super) async fn trash(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
) -> Result<ThreadChanges, MailError> {
    let destination = context.require(scope, MailboxRole::Trash, "Trash")?;
    let targets: Vec<_> = context.copies_outside(MailboxRole::Trash).collect();

    remember_taken(scope, &targets, &destination.path).await;
    move_copies(scope, targets, &destination.path).await
}

pub(super) async fn move_to_spam(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
) -> Result<ThreadChanges, MailError> {
    let destination = context.require(scope, MailboxRole::Junk, "Spam")?;
    let mut outside = context.copies_outside(MailboxRole::Junk).peekable();

    if outside.peek().is_none() {
        return Ok(ThreadChanges::default());
    }

    let received: Vec<_> = outside.filter(|copy| !is_own_copy(copy)).collect();

    if received.is_empty() {
        return Err(scope.refusal("Only your own messages are in this conversation"));
    }

    remember_taken(scope, &received, &destination.path).await;
    move_copies(scope, received, &destination.path).await
}

/// Remembers where the copies an action is about to move into Trash or Spam are, so its Undo can
/// put each back. Outside Gmail a copy there no longer says where it was: restored into the Inbox
/// alike, two copies of one message would both land there, a folder would lose its mail, and a
/// reply would leave Sent. Gmail keeps a message's labels itself.
async fn remember_taken(scope: &mut SyncScope<'_>, taken: &[&ThreadLocation], held_in: &str) {
    if scope.dialect != DialectKind::Generic {
        return;
    }

    let moved: HashSet<&MessageId> = taken.iter().map(|copy| &copy.message_id).collect();
    let moved: Vec<MessageId> = moved.into_iter().cloned().collect();
    let origins: Vec<CopyOrigin> = taken
        .iter()
        .map(|copy| CopyOrigin {
            mailbox_path: copy.mailbox_path.clone(),
            message_id: copy.message_id.clone(),
        })
        .collect();

    scope
        .store
        .remember_copy_origins(&scope.account_id, &moved, &origins, held_in)
        .await;
}

/// Out of Spam or Trash. Outside Gmail, each copy Trash or Report spam took returns to the mailbox
/// it came from, one remembered origin per copy, while that mailbox is still there and is not Spam
/// or Trash itself. A message with nothing remembered goes to the Inbox with every copy: mail the
/// server filed as spam, mail trashed elsewhere, anything after a restart. Gmail's restore is
/// unchanged: it was verified only into the Inbox.
///
/// A message an action took copies of gets back exactly as many, out of the mailbox the action put
/// them in. A copy that was there before (the same mail delivered twice, one copy deleted
/// elsewhere) stays, or Undo would put a second copy in the Inbox, and so does a copy in the other
/// of Trash and Spam. Copies of one message cannot be told apart by what they hold, so the ones
/// restored are those with the highest UIDs, which the action filed last. When none of the
/// message's copies is where the action put them any more, what was remembered says nothing, and
/// every copy goes to the Inbox.
pub(super) async fn move_to_inbox(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
) -> Result<ThreadChanges, MailError> {
    if scope.dialect == DialectKind::Gmail {
        return move_copies(scope, context.discarded().collect(), INBOX_PATH).await;
    }

    let copies_of = group_in_order(
        context
            .discarded()
            .map(|copy| (copy.message_id.clone(), copy)),
    );
    let message_ids: Vec<MessageId> = copies_of.iter().map(|(id, _)| id.clone()).collect();
    let taken = scope
        .store
        .copy_origins(&scope.account_id, &message_ids)
        .await;
    let mut restored: Vec<(&str, &ThreadLocation)> = Vec::new();

    for (message_id, copies) in copies_of {
        let remembered = taken.get(&message_id);
        let mut held: Vec<_> = copies
            .iter()
            .copied()
            .filter(|copy| remembered.is_some_and(|taken| taken.held_in == copy.mailbox_path))
            .collect();
        held.sort_by_key(|copy| std::cmp::Reverse(copy.uid));

        match remembered {
            Some(remembered) if !held.is_empty() => {
                restored.extend(remembered.origins.iter().zip(held).map(|(origin, copy)| {
                    let destination = if context.is_restorable(origin) {
                        origin
                    } else {
                        INBOX_PATH
                    };

                    (destination, copy)
                }));
            }
            _ => restored.extend(copies.into_iter().map(|copy| (INBOX_PATH, copy))),
        }
    }

    let changes = move_copies_to(scope, &group_in_order(restored)).await?;
    scope
        .store
        .forget_copy_origins(&scope.account_id, &message_ids)
        .await;

    Ok(changes)
}

/// Permanent deletion of the copies in Spam or Trash, as Gmail's "Delete forever" does: messages
/// of the conversation kept elsewhere stay.
pub(super) async fn delete_forever(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
) -> Result<ThreadChanges, MailError> {
    let groups = group_by_mailbox(context.discarded());

    if groups.is_empty() {
        return Err(scope.refusal("Only conversations in Spam or Trash can be permanently deleted"));
    }

    for group in &groups {
        scope
            .session
            .expunge(group.path, group.uid_validity, &group.uids)
            .await?;
    }

    let paths: Vec<&str> = groups.iter().map(|group| group.path).collect();
    let refreshed = refresh_mailboxes(scope, &paths).await?;

    // The expunged messages are gone for good, even while a skeleton walk keeps the general
    // clean-up waiting.
    let message_ids: HashSet<&MessageId> =
        context.discarded().map(|copy| &copy.message_id).collect();
    let deleted = scope
        .store
        .remove_messages_without_copies(
            &scope.account_id,
            message_ids.into_iter().cloned().collect(),
        )
        .await?;

    Ok(merge_thread_changes([refreshed, deleted]))
}
