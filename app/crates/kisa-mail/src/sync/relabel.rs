//! Reading the labels of cached copies again after a label was renamed, a slice at a time.

use crate::errors::MailError;
use crate::ids::AccountId;
use crate::session::UidSelection;
use crate::store::{LabelCursorUpdate, MailStore, MailboxProgress, MailboxRecord, ThreadChanges};
use crate::sync::metadata::{change_fields, to_location_changes};
use crate::sync::{FLAG_SLICE_SIZE, SyncScope, to_imap_mailbox};

/// Has [`relabel_step`] read the labels of these mailboxes' cached copies again, from the newest
/// down. A mailbox with nothing cached has nothing to read.
pub async fn start_relabel(
    store: &dyn MailStore,
    account_id: &AccountId,
    records: &[MailboxRecord],
) -> Result<(), MailError> {
    for record in records {
        if let Some(uid_next) = record.uid_next
            && record.skeleton_floor.unwrap_or(uid_next) < uid_next
        {
            let progress = MailboxProgress {
                label_cursor: LabelCursorUpdate::Set(uid_next),
                ..MailboxProgress::default()
            };

            store
                .apply_location_changes(account_id, &record.path, Vec::new(), progress)
                .await?;
        }
    }

    Ok(())
}

/// Reads the labels of one slice of cached copies again, below the label cursor of the first
/// mailbox that has one, and moves the cursor down in the same transaction; past the oldest cached
/// copy the cursor is cleared. `None` when no mailbox has a label reread left.
pub async fn relabel_step(scope: &mut SyncScope<'_>) -> Result<Option<ThreadChanges>, MailError> {
    let store = scope.store;
    let next = store
        .get_mailboxes(&scope.account_id)
        .await?
        .into_iter()
        .filter(|record| record.synced)
        .find_map(|record| record.label_cursor.map(|cursor| (record, cursor)));

    let Some((record, cursor)) = next else {
        return Ok(None);
    };

    let floor = record.skeleton_floor.unwrap_or(cursor);
    let mut fetched = Vec::new();
    let mut label_cursor = LabelCursorUpdate::Clear;

    // A mailbox without a UIDVALIDITY has nothing cached to read again.
    if let Some(uid_validity) = record.uid_validity
        && floor < cursor
        && let Some(start) = store
            .uid_window_start(&scope.account_id, &record.path, cursor, FLAG_SLICE_SIZE)
            .await?
    {
        label_cursor = LabelCursorUpdate::Set(start);
        fetched = scope
            .session
            .fetch(
                &record.path,
                uid_validity,
                &UidSelection::Range {
                    from: start.max(floor),
                    to: Some(cursor.saturating_sub(1)),
                },
                &change_fields(scope.dialect),
                None,
            )
            .await?;
    }

    store
        .apply_location_changes(
            &scope.account_id,
            &record.path,
            to_location_changes(scope.dialect, &to_imap_mailbox(&record), &fetched),
            MailboxProgress {
                label_cursor,
                ..MailboxProgress::default()
            },
        )
        .await
        .map(Some)
}
