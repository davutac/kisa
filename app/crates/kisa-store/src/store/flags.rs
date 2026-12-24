//! New flags and labels for copies already cached.

use std::collections::{HashMap, HashSet};

use kisa_contracts::EpochMs;
use kisa_mail::ids::{AccountId, LabelId, MessageId, Uid};
use kisa_mail::store::{LocationChange, MailboxProgress, ThreadChanges};
use rusqlite::{Transaction, params};
use serde::Serialize;

use super::mailboxes::save_progress;
use crate::projections::{recompute_from_messages, sort_labels};
use crate::sql::{Decimal, ID_CHUNK_SIZE, Id, Json, execute, query_all, to_json};

pub(super) fn apply_location_changes(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    path: &str,
    changes: Vec<LocationChange>,
    progress: &MailboxProgress,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let touched = apply(transaction, account_id, path, changes, now)?;
    let result = if touched.is_empty() {
        ThreadChanges::default()
    } else {
        recompute_from_messages(transaction, account_id, touched, Vec::new(), now)?
    };
    save_progress(transaction, account_id, path, progress, now)?;

    Ok(result)
}

struct CachedCopy {
    flags: Vec<String>,
    label_ids: Vec<LabelId>,
    message_id: MessageId,
    modseq: Option<u64>,
    uid: Uid,
}

/// Gives the messages that actually changed. A server reports every copy whose mod-sequence moved,
/// including changes Kisa made itself, so an unchanged copy only gets its mod-sequence recorded. A
/// copy reported exactly as cached, as most are when flags are read again without CONDSTORE, is not
/// written at all.
fn apply(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    path: &str,
    changes: Vec<LocationChange>,
    now: EpochMs,
) -> rusqlite::Result<Vec<MessageId>> {
    const REFLAG: &str = "WITH changed AS MATERIALIZED (
      SELECT value ->> 'uid' AS uid, value ->> 'flags' AS flags,
        value ->> 'label_ids' AS label_ids, value ->> 'modseq' AS modseq
      FROM json_each(?4)
    )
    UPDATE mail_message_locations
    SET flags = changed.flags, label_ids = changed.label_ids, modseq = changed.modseq,
      updated_at = ?3
    FROM changed
    WHERE mail_message_locations.account_id = ?1 AND mail_message_locations.mailbox_path = ?2
      AND mail_message_locations.uid = changed.uid";

    const RESEQUENCE: &str = "WITH changed AS MATERIALIZED (
      SELECT value ->> 'uid' AS uid, value ->> 'modseq' AS modseq FROM json_each(?3)
    )
    UPDATE mail_message_locations
    SET modseq = changed.modseq
    FROM changed
    WHERE mail_message_locations.account_id = ?1 AND mail_message_locations.mailbox_path = ?2
      AND mail_message_locations.uid = changed.uid";

    #[derive(Serialize)]
    struct Reflagged {
        uid: Uid,
        flags: Json<Vec<String>>,
        label_ids: Json<Vec<LabelId>>,
        modseq: Decimal,
    }

    #[derive(Serialize)]
    struct Resequenced {
        uid: Uid,
        modseq: Decimal,
    }

    // A copy reported twice ends as its last report says, as if written in turn.
    let mut by_uid: HashMap<Uid, LocationChange> = changes
        .into_iter()
        .map(|change| (change.uid, change))
        .collect();
    let uids: Vec<Uid> = by_uid.keys().copied().collect();
    let mut touched = Vec::new();
    let mut reflagged = Vec::new();
    let mut resequenced = Vec::new();

    for uids in uids.chunks(ID_CHUNK_SIZE) {
        let cached = query_all(
            transaction,
            "SELECT flags, label_ids, message_id, modseq, uid FROM mail_message_locations
             WHERE account_id = ?1 AND mailbox_path = ?2
               AND uid IN (SELECT value FROM json_each(?3))",
            params![account_id.as_str(), path, to_json(uids)],
            |row| {
                Ok(CachedCopy {
                    flags: row.get::<_, Json<_>>(0)?.0,
                    label_ids: row.get::<_, Json<_>>(1)?.0,
                    message_id: row.get::<_, Id<_>>(2)?.0,
                    modseq: row.get::<_, Decimal>(3)?.0,
                    uid: row.get(4)?,
                })
            },
        )?;

        for copy in cached {
            let Some(change) = by_uid.remove(&copy.uid) else {
                continue;
            };
            let label_ids = sort_labels(change.label_ids);

            if !is_same_set(&copy.flags, &change.flags) || copy.label_ids != label_ids {
                touched.push(copy.message_id);
                reflagged.push(Reflagged {
                    uid: copy.uid,
                    flags: Json(change.flags),
                    label_ids: Json(label_ids),
                    modseq: Decimal(change.modseq),
                });
            } else if copy.modseq != change.modseq {
                resequenced.push(Resequenced {
                    uid: copy.uid,
                    modseq: Decimal(change.modseq),
                });
            }
        }
    }

    if !reflagged.is_empty() {
        execute(
            transaction,
            REFLAG,
            params![account_id.as_str(), path, now, to_json(&reflagged)],
        )?;
    }

    if !resequenced.is_empty() {
        execute(
            transaction,
            RESEQUENCE,
            params![account_id.as_str(), path, to_json(&resequenced)],
        )?;
    }

    Ok(touched)
}

fn is_same_set(left: &[String], right: &[String]) -> bool {
    let left: HashSet<&String> = left.iter().collect();

    left == right.iter().collect()
}
