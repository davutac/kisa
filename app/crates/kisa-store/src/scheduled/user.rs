//! What the user does to a scheduled message.

use kisa_contracts::{
    AccountId, DraftId, DraftInput, EpochMs, ScheduledKey, ScheduledSummary, ThreadId, fallback,
};
use kisa_db::{Db, Lane, StoreError};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{ScheduledError, State, Status, Stored, enter, load, new_rfc_message_id};
use crate::drafts::{
    DraftRow, RemovedDraft, StoredDraft, StoredDraftAttachment,
    prune_unreferenced_signature_images, read_draft_place, take_any_draft, upsert_draft,
};
use crate::sql::{Id, execute, query_all};

type Outcome<T> = Result<T, ScheduledError>;

/// A message to schedule. The caller has checked that it can be sent.
#[derive(Clone, Debug)]
pub struct NewSchedule {
    pub key: ScheduledKey,
    pub draft: DraftInput,
    /// Kisa's own copies of what `draft.attachments` names, which outlive the user's files.
    pub attachments: Vec<StoredDraftAttachment>,
    pub scheduled_at: EpochMs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scheduled {
    pub item: ScheduledSummary,
    /// What the draft attached before. Files Kisa owns and the draft no longer attaches can be
    /// deleted.
    pub previous_attachments: Vec<StoredDraftAttachment>,
}

/// What an editor leaves of a scheduled message.
#[derive(Clone, Debug)]
pub struct EditedMessage {
    pub draft: DraftInput,
    pub attachments: Vec<StoredDraftAttachment>,
    /// `None` leaves the delivery as it is.
    pub restart: Option<Restart>,
}

/// Delivery starting over because the user said so. Earlier attempts no longer count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restart {
    pub at: EpochMs,
    /// The user knows the message may already have been sent, and wants it sent again if so.
    pub allow_possible_duplicate: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one exists at a time, on its way to the caller"
)]
pub enum EditOutcome {
    /// Nothing was changed. The message may already have been sent, and the user has not said to
    /// send it again. An editor can have been open since before that was so.
    PossibleDuplicate,
    Saved {
        draft: StoredDraft,
        item: ScheduledSummary,
        previous_attachments: Vec<StoredDraftAttachment>,
    },
}

/// A message discarded by its editor or from the list.
pub type Discarded = RemovedDraft;

/// The stored message if the user can still change it.
fn changeable(
    transaction: &rusqlite::Connection,
    key: &ScheduledKey,
) -> rusqlite::Result<Outcome<Stored>> {
    Ok(match load(transaction, key)? {
        None => Err(ScheduledError::Gone),
        Some(stored) => match stored.schedule.status {
            // The window that sent it has it: see `take_back_send`.
            Status::Scheduled if stored.schedule.is_on_its_way => Err(ScheduledError::BeingSent),
            Status::Scheduled | Status::Attention => Ok(stored),
            Status::Preparing | Status::Sending => Err(ScheduledError::BeingSent),
            Status::Sent => Err(ScheduledError::Gone),
        },
    })
}

/// The stored message if it can be opened in an editor, which knows only new messages.
fn editable(
    connection: &rusqlite::Connection,
    key: &ScheduledKey,
) -> rusqlite::Result<Outcome<Stored>> {
    Ok(changeable(connection, key)?.and_then(|stored| {
        if stored.is_reply() {
            Err(ScheduledError::IsReply)
        } else {
            Ok(stored)
        }
    }))
}

fn is_connected(transaction: &Transaction<'_>, account_id: &AccountId) -> rusqlite::Result<bool> {
    transaction
        .prepare_cached("SELECT 1 FROM mail_accounts WHERE account_id = ?1")?
        .exists([account_id.as_str()])
}

/// Schedules a draft, saved before or not.
pub async fn schedule(db: &Db, request: NewSchedule) -> Result<Scheduled, ScheduledError> {
    db.write(
        Lane::Foreground,
        fallback::SCHEDULE_MAIL,
        move |transaction, now| insert(transaction, &request, now),
    )
    .await?
}

fn insert(
    transaction: &Transaction<'_>,
    request: &NewSchedule,
    now: EpochMs,
) -> rusqlite::Result<Outcome<Scheduled>> {
    let entry = Entry {
        key: &request.key,
        draft: &request.draft,
        attachments: &request.attachments,
        at: request.scheduled_at,
        is_on_its_way: false,
        rfc_message_id: new_rfc_message_id(),
    };

    let previous_attachments = match enter_new(transaction, &entry, now)? {
        Ok(previous) => previous,
        Err(refused) => return Ok(Err(refused)),
    };

    Ok(match load(transaction, &request.key)? {
        Some(stored) => Ok(Scheduled {
            item: stored.summary(&request.key),
            previous_attachments,
        }),
        None => Err(ScheduledError::Gone),
    })
}

/// A message that begins its way.
pub(super) struct Entry<'a> {
    pub key: &'a ScheduledKey,
    pub draft: &'a DraftInput,
    pub attachments: &'a [StoredDraftAttachment],
    pub at: EpochMs,
    pub is_on_its_way: bool,
    pub rfc_message_id: String,
}

/// Stores the draft and beside it when it is due. Answers what the draft attached before.
pub(super) fn enter_new(
    transaction: &Transaction<'_>,
    entry: &Entry<'_>,
    now: EpochMs,
) -> rusqlite::Result<Outcome<Vec<StoredDraftAttachment>>> {
    let key = entry.key;

    if !is_connected(transaction, &key.account_id)? {
        return Ok(Err(ScheduledError::AccountGone));
    }

    let is_scheduled = transaction
        .prepare_cached("SELECT 1 FROM scheduled_messages WHERE draft_id = ?1")?
        .exists([key.draft_id.as_str()])?;

    if is_scheduled {
        return Ok(Err(ScheduledError::AlreadyScheduled));
    }

    let existing = read_draft_place(transaction, &key.draft_id)?;

    // A draft saved before an account was chosen gets the one it is sent from.
    if existing
        .as_ref()
        .and_then(|(_, draft)| draft.account_id.as_ref())
        .is_some_and(|owner| *owner != key.account_id)
    {
        return Ok(Err(ScheduledError::AnotherAccount));
    }

    // The conversation's next draft must not replace this one.
    let draft = DraftInput {
        thread_id: None,
        ..entry.draft.clone()
    };
    upsert_draft(
        transaction,
        &DraftRow {
            input: &draft,
            attachments: entry.attachments,
            created_at: existing.as_ref().map_or(now, |(created_at, _)| *created_at),
            updated_at: now,
        },
    )?;
    execute(
        transaction,
        "INSERT INTO scheduled_messages (
           attempt_count, created_at, draft_id, is_on_its_way, next_attempt_at, reply_thread_id,
           revision, rfc_message_id, scheduled_at, status, updated_at
         ) VALUES (0, ?1, ?2, ?3, ?4, ?5, 1, ?6, ?4, 'scheduled', ?1)",
        params![
            now,
            key.draft_id.as_str(),
            entry.is_on_its_way,
            entry.at,
            entry.draft.thread_id.as_ref().map(ThreadId::as_str),
            entry.rfc_message_id,
        ],
    )?;

    Ok(Ok(existing
        .map(|(_, draft)| draft.attachments)
        .unwrap_or_default()))
}

/// A message to open in an editor.
pub async fn load_scheduled(
    db: &Db,
    key: &ScheduledKey,
) -> Result<(StoredDraft, ScheduledSummary), ScheduledError> {
    let key = key.clone();

    db.read(fallback::BEGIN_SCHEDULED_MAIL_EDIT, move |connection| {
        Ok(editable(connection, &key)?.map(|stored| {
            let item = stored.summary(&key);

            (stored.draft, item)
        }))
    })
    .await?
}

/// Stores what an editor made of a message, and starts its delivery over if asked to.
pub async fn finish_edit(
    db: &Db,
    key: &ScheduledKey,
    edited: EditedMessage,
) -> Result<EditOutcome, ScheduledError> {
    let key = key.clone();

    db.write(
        Lane::Foreground,
        fallback::FINISH_SCHEDULED_MAIL_EDIT,
        move |transaction, now| save_edited(transaction, &key, &edited, now),
    )
    .await?
}

fn save_edited(
    transaction: &Transaction<'_>,
    key: &ScheduledKey,
    edited: &EditedMessage,
    now: EpochMs,
) -> rusqlite::Result<Outcome<EditOutcome>> {
    let stored = match editable(transaction, key)? {
        Ok(stored) => stored,
        Err(refused) => return Ok(Err(refused)),
    };

    if !is_connected(transaction, &key.account_id)? {
        return Ok(Err(ScheduledError::AccountGone));
    }

    // Before anything is written, so that the editor can ask and then try again.
    if edited.restart.is_some_and(|restart| {
        stored.schedule.may_have_been_sent() && !restart.allow_possible_duplicate
    }) {
        return Ok(Ok(EditOutcome::PossibleDuplicate));
    }

    upsert_draft(
        transaction,
        &DraftRow {
            input: &edited.draft,
            attachments: &edited.attachments,
            created_at: stored.draft.created_at,
            updated_at: now,
        },
    )?;

    match edited.restart {
        Some(restart) => restart_delivery(transaction, key, &stored, restart.at, now)?,
        None => {
            execute(
                transaction,
                "UPDATE scheduled_messages SET revision = revision + 1, updated_at = ?2
                 WHERE draft_id = ?1",
                params![key.draft_id.as_str(), now],
            )?;
        }
    }

    Ok(match load(transaction, key)? {
        Some(saved) => Ok(EditOutcome::Saved {
            item: saved.summary(key),
            draft: saved.draft,
            previous_attachments: known(stored.draft),
        }),
        None => Err(ScheduledError::Gone),
    })
}

/// The files of a draft, or none if any entry cannot be read: files are deleted by this answer.
fn known(draft: StoredDraft) -> Vec<StoredDraftAttachment> {
    draft
        .attachments
        .into_iter()
        .collect::<Option<_>>()
        .unwrap_or_default()
}

fn restart_delivery(
    transaction: &Transaction<'_>,
    key: &ScheduledKey,
    stored: &Stored,
    at: EpochMs,
    now: EpochMs,
) -> rusqlite::Result<()> {
    enter(
        transaction,
        key,
        &[Status::Scheduled, Status::Attention],
        None,
        State::scheduled(at),
        now,
    )?;
    // Under the old id, a copy of the message that was sent after all would be taken for the one
    // still to be sent.
    let rfc_message_id = if stored.schedule.may_have_been_sent() {
        new_rfc_message_id()
    } else {
        stored.schedule.rfc_message_id.clone()
    };

    execute(
        transaction,
        "UPDATE scheduled_messages SET
           attempt_count = 0, last_attempt_at = NULL, rate_limit_started_at = NULL,
           rfc_message_id = ?2, scheduled_at = ?3
         WHERE draft_id = ?1",
        params![key.draft_id.as_str(), rfc_message_id, at],
    )
    .map(drop)
}

/// Sends a message as it is stored without waiting for its time.
pub async fn send_now(
    db: &Db,
    key: &ScheduledKey,
    allow_possible_duplicate: bool,
) -> Result<(), ScheduledError> {
    let key = key.clone();

    db.write(
        Lane::Foreground,
        fallback::SEND_SCHEDULED_MAIL_NOW,
        move |transaction, now| {
            let stored = match changeable(transaction, &key)? {
                Ok(stored) => stored,
                Err(refused) => return Ok(Err(refused)),
            };

            if !is_connected(transaction, &key.account_id)? {
                return Ok(Err(ScheduledError::AccountGone));
            }

            if stored.schedule.may_have_been_sent() && !allow_possible_duplicate {
                return Ok(Err(ScheduledError::PossibleDuplicate));
            }

            restart_delivery(transaction, &key, &stored, now, now).map(Ok)
        },
    )
    .await?
}

/// Takes a message off the schedule and leaves its draft among the stashed ones, or in its
/// conversation.
pub async fn cancel_to_stash(db: &Db, key: &ScheduledKey) -> Result<StoredDraft, ScheduledError> {
    let key = key.clone();

    // Come back after a power cut, it would be sent though the user was told that it will not be.
    db.write_durably(
        Lane::Foreground,
        fallback::CANCEL_SCHEDULED_MAIL_TO_STASH,
        move |transaction, now| {
            let stored = match changeable(transaction, &key)? {
                Ok(stored) => stored,
                Err(refused) => return Ok(Err(refused)),
            };

            to_draft(transaction, &key, stored, now)
        },
    )
    .await?
}

/// Makes a message an ordinary draft again, and a reply that of its conversation.
pub(super) fn to_draft(
    transaction: &Transaction<'_>,
    key: &ScheduledKey,
    stored: Stored,
    now: EpochMs,
) -> rusqlite::Result<Outcome<StoredDraft>> {
    let thread_id = stored.draft.thread_id.as_ref().map(ThreadId::as_str);
    let has_newer_reply = transaction
        .prepare_cached(
            "SELECT 1 FROM mail_drafts WHERE account_email = ?1 AND thread_id = ?2 AND id <> ?3",
        )?
        .exists(params![
            key.account_id.as_str(),
            thread_id,
            key.draft_id.as_str()
        ])?;

    if has_newer_reply {
        return Ok(Err(ScheduledError::NewerReply));
    }

    execute(
        transaction,
        "DELETE FROM scheduled_messages WHERE draft_id = ?1",
        [key.draft_id.as_str()],
    )?;
    execute(
        transaction,
        "UPDATE mail_drafts SET thread_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![key.draft_id.as_str(), thread_id, now],
    )?;

    Ok(Ok(StoredDraft {
        updated_at: now,
        ..stored.draft
    }))
}

/// Whether the user can delete a message now. One that cannot be read can only be deleted, so this
/// reads no more than it must.
fn discardable(transaction: &Transaction<'_>, key: &ScheduledKey) -> rusqlite::Result<Outcome<()>> {
    let found: Option<(String, bool)> = transaction
        .prepare_cached(
            "SELECT s.status, s.is_on_its_way FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
             WHERE s.draft_id = ?1 AND d.account_email = ?2",
        )?
        .query_row(
            params![key.draft_id.as_str(), key.account_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((status, is_on_its_way)) = found else {
        return Ok(Err(ScheduledError::Gone));
    };

    Ok(match Status::parse(&status) {
        Some(Status::Sent) => Err(ScheduledError::Gone),
        Some(Status::Preparing | Status::Sending) => Err(ScheduledError::BeingSent),
        Some(Status::Scheduled) if is_on_its_way => Err(ScheduledError::BeingSent),
        Some(Status::Scheduled | Status::Attention) | None => Ok(()),
    })
}

/// Deletes a message with its draft.
pub async fn discard_scheduled(db: &Db, key: &ScheduledKey) -> Result<Discarded, ScheduledError> {
    let key = key.clone();

    // As when it is cancelled.
    db.write_durably(
        Lane::Foreground,
        fallback::DISCARD_SCHEDULED_MAIL,
        move |transaction, _| {
            if let Err(refused) = discardable(transaction, &key)? {
                return Ok(Err(refused));
            }

            let removed = take_any_draft(transaction, &key.account_id, &key.draft_id)?;
            prune_unreferenced_signature_images(transaction, &key.account_id)?;

            Ok(removed.ok_or(ScheduledError::Gone))
        },
    )
    .await?
}

/// Takes everything a disconnected account had scheduled off the schedule, whatever became of it.
pub async fn forget_account_scheduled(
    db: &Db,
    account_id: &AccountId,
) -> Result<Vec<DraftId>, StoreError> {
    let account_id = account_id.clone();

    db.write(
        Lane::Foreground,
        "Could not delete account scheduled email",
        move |transaction, _| {
            let forgotten = query_all(
                transaction,
                "SELECT s.draft_id
                 FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
                 WHERE d.account_email = ?1",
                [account_id.as_str()],
                |row| row.get(0).map(|Id(draft_id)| draft_id),
            )?;
            execute(
                transaction,
                "DELETE FROM scheduled_messages
                 WHERE draft_id IN (SELECT id FROM mail_drafts WHERE account_email = ?1)",
                [account_id.as_str()],
            )?;

            Ok(forgotten)
        },
    )
    .await
}
