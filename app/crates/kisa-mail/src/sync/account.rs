//! One pass over an account.

use crate::errors::MailError;
use crate::ids::MailboxRole;
use crate::session::{ImapMailbox, MailboxState};
use crate::store::ThreadChanges;
use crate::sync::scope::settle;
use crate::sync::{FlagReread, MailboxSync, SyncScope, discover_mailboxes, sync_mailbox};

/// One pass over every synced mailbox. A copy that vanished from one mailbox is dropped at once,
/// but messages left without any copy are deleted only at the end of the pass, so a message moved
/// between mailboxes keeps its id and bodies when its new copy is read later in the same pass.
/// Discovery's changes go to the scope's observer when it has one, and are otherwise returned with
/// the rest.
///
/// A mailbox that will not open is left out. The pass then deletes no message for having no copy,
/// since a copy may be in the mailbox it could not read.
pub async fn sync_account(scope: &mut SyncScope<'_>) -> Result<ThreadChanges, MailError> {
    let discovery = {
        let _turn = scope.take_turn().await;

        discover_mailboxes(scope).await?
    };
    let mut saved = Vec::new();

    match scope.observer {
        Some(observer) => observer.discovered(&discovery).await,
        None => saved.push(discovery.changes),
    }

    let ended = read_mailboxes(scope, &discovery.mailboxes, &mut saved).await;

    settle(scope.observer, saved, ended).await
}

async fn read_mailboxes(
    scope: &mut SyncScope<'_>,
    mailboxes: &[ImapMailbox],
    saved: &mut Vec<ThreadChanges>,
) -> Result<(), MailError> {
    let mut is_complete = true;

    for mailbox in mailboxes {
        match read_mailbox(scope, mailbox).await? {
            Some(changes) => saved.push(changes),
            None => is_complete = false,
        }
    }

    if is_complete {
        let _turn = scope.take_turn().await;

        saved.push(scope.store.collect_orphans(&scope.account_id).await?);
    }

    Ok(())
}

/// `None` for a mailbox the pass goes on without.
async fn read_mailbox(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
) -> Result<Option<ThreadChanges>, MailError> {
    let _turn = scope.take_turn().await;

    let Some(status) = open_mailbox(scope, mailbox).await? else {
        return Ok(None);
    };

    // Read under the same turn as the step: a change made between steps may have moved this
    // mailbox's progress on.
    let records = scope.store.get_mailboxes(&scope.account_id).await?;
    let cached = records.iter().find(|record| record.path == mailbox.path);
    let options = MailboxSync {
        check_drift: true,
        reread_flags: FlagReread::All,
        status: Some(status),
    };

    sync_mailbox(scope, mailbox, cached, options)
        .await
        .map(Some)
}

/// A mailbox's `STATUS` at the start of its step, or `None` for one the pass goes on without: the
/// server lists it and refuses to open it (a shared folder without access, one deleted since the
/// list was read). Nothing of it has been read or saved at that point, so leaving it for the next
/// pass loses nothing. Any other failure, and a refusal later in the step, fails the pass.
async fn open_mailbox(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
) -> Result<Option<MailboxState>, MailError> {
    match scope.session.status(&mailbox.path).await {
        Err(MailError::MailboxMissing { .. }) if can_leave_out(mailbox) => {
            tracing::warn!(
                role = mailbox.role.as_str(),
                "a mailbox would not open and was left out of the pass"
            );

            Ok(None)
        }
        status => status.map(Some),
    }
}

/// Whether a pass can go on without a mailbox the server will not open. Not without the one an
/// account's new mail arrives in: the Inbox, or All Mail on Gmail. A pass that left that out would
/// look caught up while the account receives nothing.
fn can_leave_out(mailbox: &ImapMailbox) -> bool {
    !matches!(mailbox.role, MailboxRole::Inbox | MailboxRole::All)
}
