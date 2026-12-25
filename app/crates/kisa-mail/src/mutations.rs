//! What the user does to conversations: read, label, move, trash, restore, delete.
//!
//! Every action goes to the server first, so a refused change leaves the cache as the server has
//! it.

mod copies;
mod discard;
mod folders;
mod saved;
mod stores;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::errors::MailError;
use crate::ids::{
    AccountId, LabelId, MailboxRole, MessageId, SystemLabel, ThreadId, user_label_path,
};
use crate::store::{DialectKind, MailStore, ThreadChanges};
use crate::sync::{
    MailboxSync, SyncScope, merge_thread_changes, settle, sync_mailbox, to_imap_mailbox,
};
use copies::{ActionContext, is_own_copy};

pub use saved::{Applied, Found, KnownCopy, SavedAction, apply_saved_action};

/// What the user asked to do with one or more conversations. It is stored while it waits for the
/// server, so its serialized form must stay readable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "do")]
pub enum ThreadAction {
    DeleteForever,
    MoveToInbox,
    MoveToSpam,
    SetLabel { label_id: LabelId, applied: bool },
    SetRead { read: bool },
    Trash,
}

impl ThreadAction {
    /// Whether what `self` undoes may lie further back than `done`. Reading, a star or another label
    /// neither moves mail nor decides what an Undo of something else is about.
    pub fn sees_past(&self, done: &Self) -> bool {
        match done {
            Self::SetRead { .. } => !matches!(self, Self::SetRead { .. }),
            Self::SetLabel { label_id, .. } => {
                *label_id != SystemLabel::Inbox
                    && !matches!(self, Self::SetLabel { label_id: label, .. } if label == label_id)
            }
            _ => false,
        }
    }

    /// Whether this is what Undo asks for after `done`.
    pub fn takes_back(&self, done: &Self) -> bool {
        match (done, self) {
            (Self::Trash | Self::MoveToSpam, Self::MoveToInbox)
            | (Self::MoveToInbox, Self::MoveToSpam) => true,
            (
                Self::SetLabel { label_id, applied },
                Self::SetLabel {
                    label_id: label,
                    applied: again,
                },
            ) => label_id == label && applied != again,
            (Self::SetRead { read }, Self::SetRead { read: again }) => read != again,
            _ => false,
        }
    }
}

/// Applies an action to every cached copy of the given messages, on the server first, so a
/// refused change leaves the cache as the server has it. The cache then takes what the server
/// holds: a flag or label change reads its copies back, and a move, copy or expunge reads the
/// mailboxes it touched.
///
/// [`apply_saved_action`] is for one that may have been begun before.
pub async fn apply_thread_action(
    scope: &mut SyncScope<'_>,
    message_ids: &[MessageId],
    action: &ThreadAction,
) -> Result<ThreadChanges, MailError> {
    let mut context = action_context(scope, message_ids).await?;
    let mut steps = Vec::new();

    if takes_out_of_folder(scope.dialect, action) {
        steps.push(refresh_mailboxes(scope, &context.holding()).await?);
        context = action_context(scope, message_ids).await?;
    }

    steps.push(apply_in(scope, &context, action).await?);

    Ok(merge_thread_changes(steps))
}

/// Taking a label off that is a folder. Whether another copy survives decides between deleting and
/// archiving, so the mailboxes holding the copies are caught up before.
fn takes_out_of_folder(dialect: DialectKind, action: &ThreadAction) -> bool {
    matches!(
        action,
        ThreadAction::SetLabel { label_id, applied: false }
            if dialect != DialectKind::Gmail && user_label_path(label_id.as_str()).is_some()
    )
}

async fn action_context(
    scope: &mut SyncScope<'_>,
    message_ids: &[MessageId],
) -> Result<ActionContext, MailError> {
    Ok(ActionContext {
        locations: scope
            .store
            .message_locations(&scope.account_id, message_ids)
            .await?,
        mailboxes: scope.store.get_mailboxes(&scope.account_id).await?,
        origins: scope
            .store
            .copy_origins(&scope.account_id, message_ids)
            .await,
        before: None,
    })
}

async fn apply_in(
    scope: &mut SyncScope<'_>,
    context: &ActionContext,
    action: &ThreadAction,
) -> Result<ThreadChanges, MailError> {
    if context.locations.is_empty() {
        return Ok(ThreadChanges::default());
    }

    match action {
        ThreadAction::DeleteForever => discard::delete_forever(scope, context).await,
        ThreadAction::MoveToInbox => discard::move_to_inbox(scope, context).await,
        ThreadAction::MoveToSpam => discard::move_to_spam(scope, context).await,
        ThreadAction::SetLabel { label_id, applied } => {
            set_label(scope, context, label_id, *applied).await
        }
        ThreadAction::SetRead { read } => stores::set_read(scope, context, *read).await,
        ThreadAction::Trash => discard::trash(scope, context).await,
    }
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
