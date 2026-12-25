//! Outcomes the user has still to be told of. They wait here through a restart, so none is lost
//! when no window is open and nothing can be shown.

use kisa_contracts::{OutcomeKind, ScheduledKey};
use kisa_db::{Db, Lane, StoreError};
use rusqlite::{Row, params};

use super::delivery::read_key;
use crate::drafts::{RemovedDraft, prune_unreferenced_signature_images, take_any_draft};
use crate::sql::{execute, query_all};

const CHANGE: &str = "Could not update scheduled email";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub key: ScheduledKey,
    pub kind: OutcomeKind,
    /// Tells it from a later outcome of the same message.
    revision: i64,
}

/// Oldest first, without those the window that sent them tells of. One that cannot be read holds up no
/// other.
pub async fn list_untold(db: &Db) -> Result<Vec<Outcome>, StoreError> {
    db.read(CHANGE, |connection| {
        let untold: Vec<Option<Outcome>> = query_all(
            connection,
            "SELECT d.account_email, s.draft_id, s.status = 'sent', s.revision
             FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
             WHERE s.status IN ('sent', 'attention') AND s.notified_at IS NULL
               AND NOT s.is_on_its_way AND d.account_email IS NOT NULL
             ORDER BY s.updated_at",
            [],
            |row| Ok(read_outcome(row).ok()),
        )?;

        Ok(untold.into_iter().flatten().collect())
    })
    .await
}

fn read_outcome(row: &Row<'_>) -> rusqlite::Result<Outcome> {
    Ok(Outcome {
        key: read_key(row)?,
        kind: if row.get(2)? {
            OutcomeKind::Sent
        } else {
            OutcomeKind::Attention
        },
        revision: row.get(3)?,
    })
}

/// The user has been told. A sent message is thereby over: its draft is deleted and given back,
/// for the files Kisa kept for it.
pub async fn mark_told(db: &Db, outcome: &Outcome) -> Result<Option<RemovedDraft>, StoreError> {
    let Outcome {
        key,
        kind,
        revision,
    } = outcome.clone();

    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        let is_current = execute(
            transaction,
            "UPDATE scheduled_messages SET notified_at = ?1
             WHERE draft_id = ?2 AND revision = ?3 AND status IN ('sent', 'attention')
               AND EXISTS (SELECT 1 FROM mail_drafts d WHERE d.id = ?2 AND d.account_email = ?4)",
            params![
                now,
                key.draft_id.as_str(),
                revision,
                key.account_id.as_str()
            ],
        )? == 1;

        if !is_current || kind != OutcomeKind::Sent {
            return Ok(None);
        }

        let removed = take_any_draft(transaction, &key.account_id, &key.draft_id)?;
        prune_unreferenced_signature_images(transaction, &key.account_id)?;

        Ok(removed)
    })
    .await
}
