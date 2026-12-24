//! Changing flags and Gmail labels in place.

use crate::errors::MailError;
use crate::ids::{LabelId, MailboxRole};
use crate::mutations::copies::{ActionContext, group_by_mailbox};
use crate::mutations::refresh_mailboxes;
use crate::session::StoreOperation;
use crate::store::{ThreadChanges, ThreadLocation};
use crate::sync::{SyncScope, merge_thread_changes, reread_copies, to_imap_mailbox};

const SEEN_FLAG: &str = "\\Seen";
const FLAGGED_FLAG: &str = "\\Flagged";

/// What one store changes on a set of copies.
#[derive(Clone, Copy)]
enum Mark<'a> {
    Flag(&'a str),
    GmailLabel(&'a str),
}

fn has_flag(copy: &ThreadLocation, flag: &str) -> bool {
    copy.flags
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(flag))
}

pub(super) async fn set_read(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    read: bool,
) -> Result<ThreadChanges, MailError> {
    set_flag(scope, context, SEEN_FLAG, read).await
}

pub(super) async fn set_star(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    set_flag(scope, context, FLAGGED_FLAG, applied).await
}

async fn set_flag(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    flag: &str,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    let targets: Vec<_> = context
        .locations
        .iter()
        .filter(|copy| has_flag(copy, flag) != applied)
        .collect();

    store_on_copies(scope, context, &targets, Mark::Flag(flag), applied).await
}

/// Gmail labels are stored on the All Mail copy, by their Gmail name.
pub(super) async fn set_gmail_label(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    label_id: &LabelId,
    gmail_label: &str,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    let targets: Vec<_> = context
        .copies_in(MailboxRole::All)
        .filter(|copy| copy.label_ids.contains(label_id) != applied)
        .collect();

    store_on_copies(
        scope,
        context,
        &targets,
        Mark::GmailLabel(gmail_label),
        applied,
    )
    .await
}

/// Flag or Gmail-label stores: the server first, then the cached copies as the server holds them
/// afterwards. They are read back, not written as the store was meant to leave them: another
/// client may have changed the same copies at that moment, and a server may answer a store its own
/// way.
async fn store_on_copies(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    targets: &[&ThreadLocation],
    mark: Mark<'_>,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    let operation = if applied {
        StoreOperation::Add
    } else {
        StoreOperation::Remove
    };
    let mut results = Vec::new();

    for group in group_by_mailbox(targets.iter().copied()) {
        // Copies are dropped with their mailbox, so each has one cached.
        let Some(mailbox) = context.mailbox(group.path) else {
            continue;
        };

        match mark {
            Mark::Flag(flag) => {
                scope
                    .session
                    .set_flags(
                        group.path,
                        group.uid_validity,
                        &group.uids,
                        operation,
                        &[flag.to_owned()],
                    )
                    .await?;
            }
            Mark::GmailLabel(label) => {
                scope
                    .session
                    .set_gmail_labels(
                        group.path,
                        group.uid_validity,
                        &group.uids,
                        operation,
                        &[label.to_owned()],
                    )
                    .await?;
            }
        }

        let reread = reread_copies(
            scope,
            &to_imap_mailbox(mailbox),
            group.uid_validity,
            &group.uids,
        )
        .await?;
        results.push(reread.changes);

        if !reread.complete {
            // A copy the server did not return has left the mailbox, and reading the mailbox is
            // what finds out which.
            results.push(refresh_mailboxes(scope, &[group.path]).await?);
        }
    }

    Ok(merge_thread_changes(results))
}
