//! What the user does to conversations: read, label, move, trash, restore, delete.
//!
//! Every action goes to the server first, so a refused change leaves the cache as the server has
//! it.

mod copies;
mod discard;
mod folders;
mod stores;

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::{AccountId, LabelId, MailboxRole, SystemLabel, ThreadId, user_label_path};
use crate::store::{DialectKind, MailStore, ThreadChanges};
use crate::sync::{MailboxSync, SyncScope, settle, sync_mailbox, to_imap_mailbox};
use copies::{ActionContext, is_own_copy};

/// What the user asked to do with one or more conversations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadAction {
    DeleteForever,
    MoveToInbox,
    MoveToSpam,
    SetLabel { label_id: LabelId, applied: bool },
    SetRead { read: bool },
    Trash,
}

/// Applies an action to every cached copy of the given conversations, on the server first, so a
/// refused change leaves the cache as the server has it. The cache then takes what the server
/// holds: a flag or label change reads its copies back, and a move, copy or expunge reads the
/// mailboxes it touched.
pub async fn apply_thread_action(
    scope: &mut SyncScope<'_>,
    thread_ids: &[ThreadId],
    action: ThreadAction,
) -> Result<ThreadChanges, MailError> {
    let context = ActionContext {
        locations: scope
            .store
            .thread_locations(&scope.account_id, thread_ids)
            .await?,
        mailboxes: scope.store.get_mailboxes(&scope.account_id).await?,
    };

    if context.locations.is_empty() {
        return Ok(ThreadChanges::default());
    }

    match action {
        ThreadAction::DeleteForever => discard::delete_forever(scope, &context).await,
        ThreadAction::MoveToInbox => discard::move_to_inbox(scope, &context).await,
        ThreadAction::MoveToSpam => discard::move_to_spam(scope, &context).await,
        ThreadAction::SetLabel { label_id, applied } => {
            set_label(scope, &context, &label_id, applied).await
        }
        ThreadAction::SetRead { read } => stores::set_read(scope, &context, read).await,
        ThreadAction::Trash => discard::trash(scope, &context).await,
    }
}

/// Marks every copy of a conversation's messages read or unread.
pub async fn set_thread_read(
    scope: &mut SyncScope<'_>,
    thread_id: &ThreadId,
    read: bool,
) -> Result<ThreadChanges, MailError> {
    apply_thread_action(
        scope,
        std::slice::from_ref(thread_id),
        ThreadAction::SetRead { read },
    )
    .await
}

async fn set_label(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    label_id: &LabelId,
    applied: bool,
) -> Result<ThreadChanges, MailError> {
    let is_gmail = scope.dialect == DialectKind::Gmail;

    if user_label_path(label_id.as_str()).is_some() {
        let Some(mailbox) = context.label_mailbox(scope.dialect, label_id) else {
            return Err(label_not_available(scope));
        };

        return if is_gmail {
            stores::set_gmail_label(scope, context, label_id, &mailbox.path, applied).await
        } else {
            folders::set_folder_label(scope, context, mailbox, applied).await
        };
    }

    if *label_id == SystemLabel::Starred {
        return stores::set_star(scope, context, applied).await;
    }

    if *label_id == SystemLabel::Unread {
        return stores::set_read(scope, context, !applied).await;
    }

    if is_gmail && let Some(name) = gmail_label_name(label_id) {
        return stores::set_gmail_label(scope, context, label_id, name, applied).await;
    }

    if !is_gmail && *label_id == SystemLabel::Inbox {
        return folders::set_folder_inbox(scope, context, applied).await;
    }

    Err(label_not_available(scope))
}

/// Gmail's own names for the system labels a client may add or remove.
fn gmail_label_name(label_id: &LabelId) -> Option<&'static str> {
    if *label_id == SystemLabel::Important {
        Some("\\Important")
    } else if *label_id == SystemLabel::Inbox {
        Some("\\Inbox")
    } else {
        None
    }
}

fn label_not_available(scope: &SyncScope<'_>) -> MailError {
    scope.refusal("This label is no longer available")
}

/// Catches the cache up with mailboxes a move, copy or expunge touched. The moved copies vanish
/// from one and arrive in the other under new UIDs; the message keeps its id, so its body is not
/// downloaded again.
pub async fn refresh_mailboxes(
    scope: &mut SyncScope<'_>,
    paths: &[&str],
) -> Result<ThreadChanges, MailError> {
    let mut saved = Vec::new();
    let mut records = scope.store.get_mailboxes(&scope.account_id).await?;
    records.retain(|record| {
        record.synced
            && (paths.contains(&record.path.as_str())
                // Gmail files every move into Inbox or out of Spam and Trash through All Mail.
                || (scope.dialect == DialectKind::Gmail && record.role == MailboxRole::All))
    });

    let mut ended = Ok(());

    // A mailbox that fails takes the result with it, while the ones before it stay caught up: see
    // `SyncObserver::salvaged`.
    for record in &records {
        let mailbox = to_imap_mailbox(record);

        match sync_mailbox(scope, &mailbox, Some(record), MailboxSync::default()).await {
            Ok(changes) => saved.push(changes),
            Err(failure) => {
                ended = Err(failure);
                break;
            }
        }
    }

    settle(scope.observer, saved, ended).await
}

/// Conversations split for Report spam.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportableThreads {
    pub own_only: Vec<ThreadId>,
    pub reportable: Vec<ThreadId>,
}

/// Splits conversations for Report spam by what the cache holds. One whose every copy is the
/// user's own has nothing to report, and Report spam refuses it; across a selection it is set
/// apart so it fails alone instead of riding along, unchanged, with the others in its round. One
/// without a cached copy stays with the rest, where the action leaves it as it is.
pub async fn partition_reportable_threads(
    store: &dyn MailStore,
    account_id: &AccountId,
    thread_ids: &[ThreadId],
) -> Result<ReportableThreads, MailError> {
    let locations = store.thread_locations(account_id, thread_ids).await?;
    let cached: HashSet<&ThreadId> = locations.iter().map(|copy| &copy.thread_id).collect();
    let received: HashSet<&ThreadId> = locations
        .iter()
        .filter(|copy| !is_own_copy(copy))
        .map(|copy| &copy.thread_id)
        .collect();
    let (own_only, reportable) = thread_ids
        .iter()
        .cloned()
        .partition(|thread| cached.contains(thread) && !received.contains(thread));

    Ok(ReportableThreads {
        own_only,
        reportable,
    })
}
