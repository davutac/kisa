//! Saved drafts: stashed new messages, and at most one reply or forward for each conversation.
//!
//! This module owns the rows. The files a draft attaches, the draft held while its sending can
//! still be undone, and telling the windows belong to the callers, which is why a write gives back
//! what it replaced or removed. A draft scheduled for sending changes only through
//! [`scheduled`](crate::scheduled).

mod attachments;
mod rows;
mod signature_images;

use std::collections::HashSet;

use kisa_contracts::{
    AccountId, DraftDiscard, DraftId, DraftInput, DraftKind, EpochMs, ThreadId, ThreadKey, fallback,
};
use kisa_db::{Db, Lane, StoreError};
use kisa_text::whitespace::trim;
use rusqlite::{OptionalExtension, Transaction, params};

use crate::sql::{Id, execute, query_all, to_json};

pub use attachments::StoredDraftAttachment;
pub use rows::StoredDraft;
pub use signature_images::prune_unreferenced_signature_images;

pub(crate) use rows::{DRAFT_COLUMNS, DraftRow, read_draft, upsert_draft};

/// A draft that was not saved or discarded, displayed as the sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{what}")]
pub struct DraftError {
    pub what: &'static str,
    pub reason: DraftErrorReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DraftErrorReason {
    /// The draft does not hold together: a reply without its conversation, say, or another
    /// account's signature.
    InvalidContext,
    UnknownAccount,
    /// It waits to be sent, and is edited and discarded as scheduled mail.
    Scheduled,
    Store(StoreError),
}

type Outcome<T> = Result<T, DraftErrorReason>;

/// What saving a draft did.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedDraft {
    pub created_at: EpochMs,
    pub updated_at: EpochMs,
    /// What the draft, and the one it replaced, attached before. Files Kisa owns and the draft no
    /// longer attaches can be deleted.
    pub previous_attachments: Vec<StoredDraftAttachment>,
    /// The conversation's draft that this one took the place of.
    pub replaced_draft_id: Option<DraftId>,
}

/// A draft that is gone.
#[derive(Clone, Debug, PartialEq)]
pub struct RemovedDraft {
    pub account_id: Option<AccountId>,
    pub attachments: Vec<StoredDraftAttachment>,
    pub thread_id: Option<ThreadId>,
}

/// Saves a draft. `attachments` are the files behind `input.attachments`, which name them by
/// references valid only in one window. A conversation keeps one draft, so another one's is
/// replaced.
pub async fn save_draft(
    db: &Db,
    input: &DraftInput,
    attachments: Vec<StoredDraftAttachment>,
) -> Result<SavedDraft, DraftError> {
    const WHAT: &str = fallback::SAVE_DRAFT;

    if !is_consistent(input) {
        return Err(DraftError {
            what: WHAT,
            reason: DraftErrorReason::InvalidContext,
        });
    }

    let input = input.clone();
    let saved = db.write(Lane::Foreground, WHAT, move |transaction, now| {
        save(transaction, &input, &attachments, now)
    });

    settle(WHAT, saved.await)
}

/// Discards a draft of the account, or one without an account; `None` when there is none.
pub async fn discard_draft(
    db: &Db,
    request: &DraftDiscard,
) -> Result<Option<RemovedDraft>, DraftError> {
    const WHAT: &str = fallback::DISCARD_DRAFT;

    let request = request.clone();
    let removed = db.write(Lane::Foreground, WHAT, move |transaction, _| {
        discard(transaction, request.account_id.as_ref(), &request.draft_id)
    });

    settle(WHAT, removed.await)
}

/// The new messages set aside in these accounts, and those without an account, latest first.
/// Scheduled ones are not stashed.
pub async fn list_stashed_drafts(
    db: &Db,
    account_ids: &[AccountId],
) -> Result<Vec<StoredDraft>, StoreError> {
    let accounts = to_json(account_ids);

    db.read(fallback::LIST_STASHED_DRAFTS, move |connection| {
        query_all(
            connection,
            &format!(
                "SELECT {DRAFT_COLUMNS} FROM mail_drafts d
                 WHERE d.kind = 'new'
                   AND (d.account_email IS NULL
                     OR d.account_email IN (SELECT value FROM json_each(?1)))
                   AND NOT EXISTS (SELECT 1 FROM scheduled_messages s WHERE s.draft_id = d.id)
                 ORDER BY d.updated_at DESC"
            ),
            [accounts],
            read_draft,
        )
    })
    .await
}

/// The reply or forward saved in a conversation.
pub async fn load_thread_draft(
    db: &Db,
    key: &ThreadKey,
) -> Result<Option<StoredDraft>, StoreError> {
    let key = key.clone();

    db.read(fallback::LOAD_THREAD_DRAFT, move |connection| {
        connection
            .prepare_cached(&format!(
                "SELECT {DRAFT_COLUMNS} FROM mail_drafts d
                 WHERE d.account_email = ?1 AND d.thread_id = ?2"
            ))?
            .query_row(
                params![key.account_id.as_str(), key.thread_id.as_str()],
                read_draft,
            )
            .optional()
    })
    .await
}

/// A draft of the account by its id.
pub async fn load_draft(
    db: &Db,
    account_id: &AccountId,
    draft_id: &DraftId,
) -> Result<Option<StoredDraft>, StoreError> {
    let (account_id, draft_id) = (account_id.clone(), draft_id.clone());

    db.read("Could not load the draft", move |connection| {
        connection
            .prepare_cached(&format!(
                "SELECT {DRAFT_COLUMNS} FROM mail_drafts d
                 WHERE d.id = ?1 AND d.account_email = ?2"
            ))?
            .query_row(params![draft_id.as_str(), account_id.as_str()], read_draft)
            .optional()
    })
    .await
}

/// Deletes a disconnected account's drafts, and with them its scheduled mail. Gives what they
/// attached.
pub async fn forget_account_drafts(
    db: &Db,
    account_id: &AccountId,
) -> Result<Vec<StoredDraftAttachment>, StoreError> {
    let account_id = account_id.clone();

    db.write(
        Lane::Foreground,
        "Could not delete account drafts",
        move |transaction, _| {
            let attached = query_all(
                transaction,
                "SELECT attachments FROM mail_drafts WHERE account_email = ?1",
                [account_id.as_str()],
                |row| attachments::known(row, 0),
            )?;
            execute(
                transaction,
                "DELETE FROM mail_drafts WHERE account_email = ?1",
                [account_id.as_str()],
            )?;

            Ok(attached.concat())
        },
    )
    .await
}

/// What every draft attaches. A file Kisa owns that is not among them belongs to no draft.
pub async fn all_draft_attachments(db: &Db) -> Result<Vec<StoredDraftAttachment>, StoreError> {
    db.read("Could not reconcile draft files", |connection| {
        query_all(
            connection,
            "SELECT attachments FROM mail_drafts",
            [],
            |row| attachments::known(row, 0),
        )
        .map(|attached| attached.concat())
    })
    .await
}

/// What a scheduled message that is still to go out attaches.
pub struct ScheduledFiles {
    pub draft_id: DraftId,
    pub attachments: Vec<StoredDraftAttachment>,
    /// The column as it was read.
    stored: String,
}

/// Messages waiting to be sent, and what they attach. One with an entry that cannot be read is
/// left out: sending it asks the user.
pub async fn scheduled_files(db: &Db) -> Result<Vec<ScheduledFiles>, StoreError> {
    db.read("Could not prepare scheduled attachments", |connection| {
        let found = query_all(
            connection,
            "SELECT d.id, d.attachments FROM mail_drafts d
             JOIN scheduled_messages s ON s.draft_id = d.id
             WHERE s.status <> 'sent' AND d.account_email IS NOT NULL",
            [],
            |row| {
                let Id(draft_id) = row.get(0)?;

                Ok(ScheduledFiles {
                    draft_id,
                    attachments: attachments::known(row, 1)?,
                    stored: row.get(1)?,
                })
            },
        )?;

        Ok(found
            .into_iter()
            .filter(|files| !files.attachments.is_empty())
            .collect())
    })
    .await
}

/// Points a message at copies of its files. False when it attaches something else by now.
pub async fn replace_scheduled_files(
    db: &Db,
    files: ScheduledFiles,
    copies: Vec<StoredDraftAttachment>,
) -> Result<bool, StoreError> {
    db.write(
        Lane::Foreground,
        "Could not prepare scheduled attachments",
        move |transaction, _| {
            let changed = execute(
                transaction,
                "UPDATE mail_drafts SET attachments = ?1 WHERE id = ?2 AND attachments = ?3",
                params![to_json(&copies), files.draft_id.as_str(), files.stored],
            )?;

            Ok(changed > 0)
        },
    )
    .await
}

fn settle<T>(what: &'static str, result: Result<Outcome<T>, StoreError>) -> Result<T, DraftError> {
    result
        .map_err(DraftErrorReason::Store)
        .and_then(|outcome| outcome)
        .map_err(|reason| DraftError { what, reason })
}

/// A new message belongs to no conversation, and a reply or forward names its account, message and
/// conversation. A signature is that of the draft's account, and not empty.
fn is_consistent(input: &DraftInput) -> bool {
    let has_context = match input.kind {
        DraftKind::New => input.message_id.is_none() && input.thread_id.is_none(),
        DraftKind::Forward | DraftKind::Reply | DraftKind::ReplyAll => {
            input.account_id.is_some() && input.message_id.is_some() && input.thread_id.is_some()
        }
    };

    has_context
        && input.signature.as_ref().is_none_or(|signature| {
            input.account_id.as_ref() == Some(&signature.account_id)
                && !input.signature_removed
                && (!trim(&signature.html).is_empty() || !trim(&signature.text).is_empty())
        })
}

/// What a write needs of the draft it replaces or removes.
struct Existing {
    id: DraftId,
    created_at: EpochMs,
    removed: RemovedDraft,
    has_signature_image: bool,
}

const EXISTING_COLUMNS: &str = "d.id, d.created_at, d.account_email, d.thread_id, d.attachments,
    d.signature_snapshot ->> '$.imageAssetId' IS NOT NULL";

fn read_existing(row: &rusqlite::Row<'_>) -> rusqlite::Result<Existing> {
    let Id(id) = row.get(0)?;
    let account_id: Option<Id<AccountId>> = row.get(2)?;
    let thread_id: Option<Id<ThreadId>> = row.get(3)?;

    Ok(Existing {
        id,
        created_at: row.get(1)?,
        removed: RemovedDraft {
            account_id: account_id.map(|Id(account_id)| account_id),
            attachments: attachments::known(row, 4)?,
            thread_id: thread_id.map(|Id(thread_id)| thread_id),
        },
        has_signature_image: row.get(5)?,
    })
}

fn save(
    transaction: &Transaction<'_>,
    input: &DraftInput,
    attachments: &[StoredDraftAttachment],
    now: EpochMs,
) -> rusqlite::Result<Outcome<SavedDraft>> {
    if let Some(account_id) = &input.account_id
        && !transaction
            .prepare_cached("SELECT 1 FROM mail_accounts WHERE account_id = ?1")?
            .exists([account_id.as_str()])?
    {
        return Ok(Err(DraftErrorReason::UnknownAccount));
    }

    if is_scheduled(transaction, &input.id)? {
        return Ok(Err(DraftErrorReason::Scheduled));
    }

    let existing = read_existing_draft(transaction, &input.id)?;
    let replaced = match input.account_id.as_ref().zip(input.thread_id.as_ref()) {
        Some((account_id, thread_id)) => replace_thread_draft(transaction, account_id, thread_id)?,
        None => None,
    };
    let replaced = replaced.filter(|replaced| replaced.id != input.id);
    let created_at = existing
        .as_ref()
        .map_or(now, |existing| existing.created_at);

    upsert_draft(
        transaction,
        &DraftRow {
            input,
            attachments,
            created_at,
            updated_at: now,
        },
    )?;

    let replaced_draft_id = replaced.as_ref().map(|replaced| replaced.id.clone());
    let previous: Vec<Existing> = existing.into_iter().chain(replaced).collect();
    prune_images_of(transaction, &previous)?;

    Ok(Ok(SavedDraft {
        created_at,
        updated_at: now,
        previous_attachments: previous
            .into_iter()
            .flat_map(|draft| draft.removed.attachments)
            .collect(),
        replaced_draft_id,
    }))
}

/// Makes room for a conversation's draft: a unique index allows only one.
fn replace_thread_draft(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    thread_id: &ThreadId,
) -> rusqlite::Result<Option<Existing>> {
    let key = params![account_id.as_str(), thread_id.as_str()];
    let replaced = transaction
        .prepare_cached(&format!(
            "SELECT {EXISTING_COLUMNS} FROM mail_drafts d
             WHERE d.account_email = ?1 AND d.thread_id = ?2"
        ))?
        .query_row(key, read_existing)
        .optional()?;
    execute(
        transaction,
        "DELETE FROM mail_drafts WHERE account_email = ?1 AND thread_id = ?2",
        key,
    )?;

    Ok(replaced)
}

fn discard(
    transaction: &Transaction<'_>,
    account_id: Option<&AccountId>,
    draft_id: &DraftId,
) -> rusqlite::Result<Outcome<Option<RemovedDraft>>> {
    let removed = transaction
        .prepare_cached(&format!(
            "SELECT {EXISTING_COLUMNS} FROM mail_drafts d
             WHERE d.id = ?1 AND d.account_email IS ?2"
        ))?
        .query_row(
            params![draft_id.as_str(), account_id.map(AccountId::as_str)],
            read_existing,
        )
        .optional()?;

    let Some(removed) = removed else {
        return Ok(Ok(None));
    };

    if is_scheduled(transaction, draft_id)? {
        return Ok(Err(DraftErrorReason::Scheduled));
    }

    execute(
        transaction,
        "DELETE FROM mail_drafts WHERE id = ?1",
        [draft_id.as_str()],
    )?;
    let previous = [removed];
    prune_images_of(transaction, &previous)?;
    let [removed] = previous;

    Ok(Ok(Some(removed.removed)))
}

/// The creation time and what else a write replaces of the draft with this id, if there is one.
pub(crate) fn read_draft_place(
    transaction: &Transaction<'_>,
    draft_id: &DraftId,
) -> rusqlite::Result<Option<(EpochMs, RemovedDraft)>> {
    let existing = read_existing_draft(transaction, draft_id)?;

    Ok(existing.map(|draft| (draft.created_at, draft.removed)))
}

fn read_existing_draft(
    transaction: &Transaction<'_>,
    draft_id: &DraftId,
) -> rusqlite::Result<Option<Existing>> {
    transaction
        .prepare_cached(&format!(
            "SELECT {EXISTING_COLUMNS} FROM mail_drafts d WHERE d.id = ?1"
        ))?
        .query_row([draft_id.as_str()], read_existing)
        .optional()
}

/// Deletes an account's draft and gives what was deleted. Its schedule goes with it.
pub(crate) fn take_draft(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    draft_id: &DraftId,
) -> rusqlite::Result<Option<RemovedDraft>> {
    let existing = read_existing_draft(transaction, draft_id)?
        .map(|draft| draft.removed)
        .filter(|draft| draft.account_id.as_ref() == Some(account_id));

    if existing.is_some() {
        execute(
            transaction,
            "DELETE FROM mail_drafts WHERE id = ?1",
            [draft_id.as_str()],
        )?;
    }

    Ok(existing)
}

/// As [`take_draft`], also if what is stored of the draft cannot be read. Then only its files in its own
/// folder are known.
pub(crate) fn take_any_draft(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    draft_id: &DraftId,
) -> rusqlite::Result<Option<RemovedDraft>> {
    match take_draft(transaction, account_id, draft_id) {
        // The database failed, and not the draft.
        Err(error @ rusqlite::Error::SqliteFailure(..)) if !is_malformed_json(&error) => Err(error),
        Err(_) => {
            let deleted = execute(
                transaction,
                "DELETE FROM mail_drafts WHERE id = ?1 AND account_email = ?2",
                params![draft_id.as_str(), account_id.as_str()],
            )?;

            Ok((deleted > 0).then(|| RemovedDraft {
                account_id: Some(account_id.clone()),
                attachments: Vec::new(),
                thread_id: None,
            }))
        }
        taken => taken,
    }
}

/// SQLite's own functions refuse a text that is no JSON with its general error code.
fn is_malformed_json(error: &rusqlite::Error) -> bool {
    matches!(error, rusqlite::Error::SqliteFailure(_, Some(message)) if message.contains("malformed JSON"))
}

fn is_scheduled(transaction: &Transaction<'_>, draft_id: &DraftId) -> rusqlite::Result<bool> {
    transaction
        .prepare_cached("SELECT 1 FROM scheduled_messages WHERE draft_id = ?1")?
        .exists([draft_id.as_str()])
}

/// Drops the signature images that only these former drafts used.
fn prune_images_of(transaction: &Transaction<'_>, drafts: &[Existing]) -> rusqlite::Result<()> {
    let accounts: HashSet<&AccountId> = drafts
        .iter()
        .filter(|draft| draft.has_signature_image)
        .filter_map(|draft| draft.removed.account_id.as_ref())
        .collect();

    accounts
        .into_iter()
        .try_for_each(|account_id| prune_unreferenced_signature_images(transaction, account_id))
}
