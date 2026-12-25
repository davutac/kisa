//! Messages the user sends now.
//!
//! One is stored before the window hears that it is being sent, and is due when its Undo delay has
//! passed. It stops being on its way when it is sent, when it becomes a draft again, or when it is
//! [revealed](reveal_send): it could not go out for now, and is from then on ordinary scheduled mail.

use kisa_contracts::{DraftId, DraftInput, EpochMs, ScheduledKey};
use kisa_db::{Db, Lane, StoreError};
use rusqlite::{Transaction, params};

use super::delivery::read_key;
use super::user::{Entry, enter_new, to_draft};
use super::{ScheduledError, Status, load};
use crate::drafts::{
    RemovedDraft, StoredDraft, StoredDraftAttachment, prune_unreferenced_signature_images,
    take_draft,
};
use crate::sql::{execute, query_all, to_json};

const SEND: &str = "Could not send message";
const CHANGE: &str = "Could not update a message being sent";

/// A message to send. The caller has checked that it can be sent.
#[derive(Clone, Debug)]
pub struct NewSend {
    pub key: ScheduledKey,
    pub draft: DraftInput,
    /// Kisa's own copies of what `draft.attachments` names, which outlive the user's files.
    pub attachments: Vec<StoredDraftAttachment>,
    pub at: EpochMs,
    /// Kept through every attempt, so that the message can be found in sent mail.
    pub rfc_message_id: String,
}

/// Stores a message to send. Once this answers, it goes out whatever happens to the app. Gives what
/// its draft attached before.
pub async fn begin_send(
    db: &Db,
    send: NewSend,
) -> Result<Vec<StoredDraftAttachment>, ScheduledError> {
    // The window closes on this answer, so not even a power cut may undo it.
    db.write_durably(Lane::Foreground, SEND, move |transaction, now| {
        let entry = Entry {
            key: &send.key,
            draft: &send.draft,
            attachments: &send.attachments,
            at: send.at,
            is_on_its_way: true,
            rfc_message_id: send.rfc_message_id.clone(),
        };

        enter_new(transaction, &entry, now)
    })
    .await?
}

/// Undo: makes the message a draft again, unless an attempt to send it has begun.
pub async fn take_back_send(db: &Db, key: &ScheduledKey) -> Result<StoredDraft, ScheduledError> {
    let key = key.clone();

    // Come back after a power cut, it would be sent though the user was told that it will not be.
    db.write_durably(
        Lane::Foreground,
        CHANGE,
        move |transaction, now| match load(transaction, &key)? {
            Some(stored)
                if stored.schedule.is_on_its_way && stored.schedule.status == Status::Scheduled =>
            {
                to_draft(transaction, &key, stored, now)
            }
            Some(_) => Ok(Err(ScheduledError::BeingSent)),
            None => Ok(Err(ScheduledError::Gone)),
        },
    )
    .await?
}

/// Lists a message with scheduled mail from now on.
pub async fn reveal_send(db: &Db, key: &ScheduledKey) -> Result<(), StoreError> {
    let key = key.clone();

    db.write(Lane::Foreground, CHANGE, move |transaction, _| {
        reveal(transaction, &key)
    })
    .await
}

pub(super) fn reveal(transaction: &Transaction<'_>, key: &ScheduledKey) -> rusqlite::Result<()> {
    execute(
        transaction,
        "UPDATE scheduled_messages SET is_on_its_way = false
         WHERE draft_id = ?1 AND is_on_its_way
           AND EXISTS (SELECT 1 FROM mail_drafts d WHERE d.id = ?1 AND d.account_email = ?2)",
        params![key.draft_id.as_str(), key.account_id.as_str()],
    )
    .map(drop)
}

/// The messages on their way whose time has come and which no attempt has.
pub async fn list_due_sends(db: &Db, now: EpochMs) -> Result<Vec<ScheduledKey>, StoreError> {
    db.read(CHANGE, move |connection| {
        query_all(
            connection,
            "SELECT d.account_email, s.draft_id
             FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
             WHERE s.is_on_its_way AND s.status = 'scheduled' AND s.next_attempt_at <= ?1
               AND d.account_email IS NOT NULL",
            [now],
            read_key,
        )
    })
    .await
}

/// Ends every Undo delay but those of the messages in `except`, by their drafts.
pub async fn send_all_now(db: &Db, except: Vec<DraftId>) -> Result<(), StoreError> {
    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        execute(
            transaction,
            "UPDATE scheduled_messages SET next_attempt_at = ?1, scheduled_at = ?1
             WHERE is_on_its_way AND status = 'scheduled' AND next_attempt_at > ?1
               AND draft_id NOT IN (SELECT value FROM json_each(?2))",
            params![now, to_json(&except)],
        )
        .map(drop)
    })
    .await
}

/// Deletes a message that was sent, when the window that sent it is told.
pub async fn finish_send(db: &Db, key: &ScheduledKey) -> Result<Option<RemovedDraft>, StoreError> {
    let key = key.clone();

    db.write(Lane::Foreground, CHANGE, move |transaction, _| {
        let stored = load(transaction, &key)?;

        if stored.is_none_or(|stored| stored.schedule.status != Status::Sent) {
            return Ok(None);
        }

        let removed = take_draft(transaction, &key.account_id, &key.draft_id)?;
        prune_unreferenced_signature_images(transaction, &key.account_id)?;

        Ok(removed)
    })
    .await
}
