//! The user's changes to their mail that its server does not have yet.
//!
//! A change is saved before anything is asked of the server, and is over once the server has it or
//! has refused it for good, so quitting, a crash or a lost connection only puts it off. Each
//! account's changes are carried out one at a time, in the order they were made.

use std::collections::HashSet;

use kisa_contracts::{AccountId, EpochMs, MessageId, ThreadId, ThreadKey};
use kisa_db::{Db, Lane, StoreError};
use kisa_mail::mutations::{Found, KnownCopy, ThreadAction};
use rusqlite::{Connection, Row, Transaction, params};

use crate::projections::unique;
use crate::sql::{ID_CHUNK_SIZE, Id, Json, execute, query_all, to_json};
use crate::store::copies_of_messages;

const SAVE: &str = "Could not save the change to your mail";
const LOAD: &str = "Could not load changes to your mail";

const ALL_OF_ACCOUNT: &str =
    "SELECT id, action, attempts, message_ids, thread_ids, copies, is_quiet, done_at IS NOT NULL,
       found
     FROM mail_changes WHERE account_id = ?1 ORDER BY id";

/// How long a change that is done is kept for its Undo, which is offered for seconds.
const KEPT_FOR_UNDO_MS: EpochMs = 10 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailChange {
    pub id: i64,
    pub action: ThreadAction,
    /// How often the server was asked for it. After the first time, any part of it may be done.
    pub attempts: u32,
    /// Where the messages were before the server was first asked, or until then when it was saved.
    pub copies: Vec<KnownCopy>,
    /// What else there was then. Empty until the server was asked.
    pub found: Found,
    /// The user did not ask for it, so they need not hear that it failed.
    pub is_quiet: bool,
    pub message_ids: Vec<MessageId>,
    pub thread_ids: Vec<ThreadId>,
}

/// A change to save.
#[derive(Clone, Debug)]
pub struct NewChange {
    pub action: ThreadAction,
    pub is_quiet: bool,
    /// It takes back what was done to the same conversations before.
    pub is_undo: bool,
}

/// What became of one change that was to be saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedChange {
    /// `None` when nothing is left to do: no mail of it is known, or it only took back others.
    pub id: Option<i64>,
    /// Changes the server had not been asked for, which an Undo removed.
    pub taken_back: Vec<i64>,
}

/// Saves one action on several groups of an account's conversations, each a change of its own: all
/// of them or, if this fails, none.
///
/// An Undo first removes what it takes back, as far as the server was not asked for it. The rest is
/// saved as a change that follows, on the messages that were acted on. Where nothing is found to take
/// back, there is nothing to do.
pub async fn save_changes(
    db: &Db,
    account_id: &AccountId,
    groups: Vec<Vec<ThreadId>>,
    change: NewChange,
) -> Result<Vec<SavedChange>, StoreError> {
    let account_id = account_id.clone();

    db.write(Lane::Foreground, SAVE, move |transaction, now| {
        execute(
            transaction,
            "DELETE FROM mail_changes WHERE done_at < ?1",
            [now - KEPT_FOR_UNDO_MS],
        )?;

        groups
            .into_iter()
            .map(|group| save_one(transaction, &account_id, group, &change, now))
            .collect()
    })
    .await
}

fn save_one(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    thread_ids: Vec<ThreadId>,
    change: &NewChange,
    now: EpochMs,
) -> rusqlite::Result<SavedChange> {
    let mut thread_ids = unique(thread_ids);
    let (message_ids, removed, follows) = if change.is_undo {
        let undone = take_back(transaction, account_id, &thread_ids, &change.action)?;
        thread_ids.retain(|id| undone.traced.contains(id));

        (undone.message_ids, undone.removed, undone.follows)
    } else {
        let mut message_ids = Vec::new();

        for ids in thread_ids.chunks(ID_CHUNK_SIZE) {
            message_ids.extend(messages_of(transaction, account_id, ids)?);
        }

        (message_ids, Vec::new(), None)
    };

    if message_ids.is_empty() {
        return Ok(SavedChange {
            id: None,
            taken_back: removed,
        });
    }

    let copies: Vec<KnownCopy> = copies_of_messages(transaction, account_id, message_ids.clone())?
        .iter()
        .map(KnownCopy::from)
        .collect();
    execute(
        transaction,
        "INSERT INTO mail_changes (
           account_id, action, thread_ids, message_ids, copies, undoes, is_quiet, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            account_id.as_str(),
            to_json(&change.action),
            to_json(&thread_ids),
            to_json(&message_ids),
            to_json(&copies),
            follows,
            change.is_quiet,
            now
        ],
    )?;

    Ok(SavedChange {
        id: Some(transaction.last_insert_rowid()),
        taken_back: removed,
    })
}

#[derive(Default)]
struct Undone {
    /// The change to take back that the server was already asked for.
    follows: Option<i64>,
    /// What the changes to take back acted on, beyond those removed.
    message_ids: Vec<MessageId>,
    removed: Vec<i64>,
    /// Conversations of these.
    traced: HashSet<ThreadId>,
}

/// Finds what Undo takes back: in each conversation the newest change, if it is of that kind. One the
/// server was not asked for is removed.
fn take_back(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    thread_ids: &[ThreadId],
    undo: &ThreadAction,
) -> rusqlite::Result<Undone> {
    let mut undone = Undone::default();
    let mut wanted: HashSet<ThreadId> = thread_ids.iter().cloned().collect();

    for (change, is_done) in load_all(transaction, account_id)?.into_iter().rev() {
        if undo.sees_past(&change.action) {
            continue;
        }

        let is_whole = change.thread_ids.iter().all(|id| wanted.contains(id));
        let touched: Vec<ThreadId> = change
            .thread_ids
            .iter()
            .filter_map(|id| wanted.take(id))
            .collect();

        if touched.is_empty() || !undo.takes_back(&change.action) {
            continue;
        }

        if !is_done && change.attempts == 0 && is_whole {
            delete(transaction, change.id)?;
            undone.removed.push(change.id);
            continue;
        }

        if !is_done {
            undone.follows.get_or_insert(change.id);
        }

        let message_ids = changed_by(change);
        // By the change and not by where the messages are now: a conversation can have become part of
        // another since.
        undone.message_ids.extend(if is_whole {
            message_ids
        } else {
            still_in(transaction, account_id, &message_ids, &touched)?
        });
        undone.traced.extend(touched);
    }

    Ok(undone)
}

/// The messages a change was about, without those that were as it wanted them before.
fn changed_by(change: MailChange) -> Vec<MessageId> {
    let untouched: HashSet<MessageId> = change.found.untouched.into_iter().collect();
    let mut message_ids = change.message_ids;
    message_ids.retain(|id| !untouched.contains(id));

    message_ids
}

/// Those of the messages that are in one of the conversations.
fn still_in(
    connection: &Connection,
    account_id: &AccountId,
    message_ids: &[MessageId],
    thread_ids: &[ThreadId],
) -> rusqlite::Result<Vec<MessageId>> {
    let mut found = Vec::new();

    for ids in message_ids.chunks(ID_CHUNK_SIZE) {
        found.extend(query_all(
            connection,
            "SELECT message_id FROM mail_messages
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))
               AND thread_id IN (SELECT value FROM json_each(?3))",
            params![account_id.as_str(), to_json(ids), to_json(thread_ids)],
            |row| row.get(0).map(|Id(id)| id),
        )?);
    }

    Ok(found)
}

fn messages_of(
    connection: &Connection,
    account_id: &AccountId,
    thread_ids: &[ThreadId],
) -> rusqlite::Result<Vec<MessageId>> {
    query_all(
        connection,
        "SELECT message_id FROM mail_messages
         WHERE account_id = ?1 AND thread_id IN (SELECT value FROM json_each(?2))",
        params![account_id.as_str(), to_json(thread_ids)],
        |row| row.get(0).map(|Id(id)| id),
    )
}

/// An account's changes, oldest first.
pub async fn list_changes(db: &Db, account_id: &AccountId) -> Result<Vec<MailChange>, StoreError> {
    let account_id = account_id.clone();

    db.read(LOAD, move |connection| {
        load_changes(connection, &account_id)
    })
    .await
}

fn load_changes(
    connection: &Connection,
    account_id: &AccountId,
) -> rusqlite::Result<Vec<MailChange>> {
    let changes = load_all(connection, account_id)?.into_iter();

    Ok(changes
        .filter_map(|(change, is_done)| (!is_done).then_some(change))
        .collect())
}

/// With those that are done, each told apart by `true`.
fn load_all(
    connection: &Connection,
    account_id: &AccountId,
) -> rusqlite::Result<Vec<(MailChange, bool)>> {
    let changes = query_all(
        connection,
        ALL_OF_ACCOUNT,
        params![account_id.as_str()],
        read_change,
    )?;

    Ok(changes.into_iter().flatten().collect())
}

/// The account's oldest change.
pub async fn next_change(
    db: &Db,
    account_id: &AccountId,
) -> Result<Option<MailChange>, StoreError> {
    let account_id = account_id.clone();

    db.read(LOAD, move |connection| {
        connection
            .prepare_cached(ALL_OF_ACCOUNT)?
            .query_map(params![account_id.as_str()], read_change)?
            .find_map(|change| match change {
                Ok(Some((change, false))) => Some(Ok(change)),
                Ok(_) => None,
                Err(error) => Some(Err(error)),
            })
            .transpose()
    })
    .await
}

/// `None` for a change this version cannot read, as when a later one saved an action it does not know.
/// It is left where it is, and holds nothing else up.
fn read_change(row: &Row<'_>) -> rusqlite::Result<Option<(MailChange, bool)>> {
    Ok(try_read_change(row).ok())
}

fn try_read_change(row: &Row<'_>) -> rusqlite::Result<(MailChange, bool)> {
    let Json(action) = row.get(1)?;
    let Json(message_ids) = row.get(3)?;
    let Json(thread_ids) = row.get(4)?;
    let Json(copies) = row.get(5)?;
    let found: Option<Json<Found>> = row.get(8)?;
    let change = MailChange {
        id: row.get(0)?,
        action,
        attempts: row.get(2)?,
        copies,
        found: found.map(|Json(found)| found).unwrap_or_default(),
        is_quiet: row.get(6)?,
        message_ids,
        thread_ids,
    };

    Ok((change, row.get(7)?))
}

/// Notes that the server is about to be asked, and what there is if this is the first time.
/// `false` when an Undo has removed the change. Until this is written, nothing of it may be sent: from
/// here on Undo lets it end first.
pub async fn begin_change(
    db: &Db,
    id: i64,
    copies: Vec<KnownCopy>,
    found: Found,
) -> Result<bool, StoreError> {
    db.write(Lane::Foreground, SAVE, move |transaction, _| {
        Ok(execute(
            transaction,
            "UPDATE mail_changes
             SET copies = iif(attempts = 0, ?2, copies), found = iif(attempts = 0, ?3, found),
               attempts = attempts + 1
             WHERE id = ?1 AND done_at IS NULL",
            params![id, to_json(&copies), to_json(&found)],
        )? > 0)
    })
    .await
}

/// How often the server was asked for a change by now.
pub async fn attempts_of(db: &Db, id: i64) -> Result<u32, StoreError> {
    db.read(LOAD, move |connection| {
        connection
            .prepare_cached("SELECT coalesce(max(attempts), 0) FROM mail_changes WHERE id = ?1")?
            .query_row([id], |row| row.get(0))
    })
    .await
}

/// The server has the change. It is kept for its Undo for a while.
pub async fn finish_change(db: &Db, id: i64) -> Result<(), StoreError> {
    db.write(Lane::Foreground, SAVE, move |transaction, now| {
        stand_alone(transaction, id)?;
        execute(
            transaction,
            "UPDATE mail_changes SET done_at = ?2 WHERE id = ?1",
            params![id, now],
        )
        .map(drop)
    })
    .await
}

/// What undoes the change is an ordinary one from now on.
fn stand_alone(transaction: &Transaction<'_>, id: i64) -> rusqlite::Result<()> {
    execute(
        transaction,
        "UPDATE mail_changes SET undoes = NULL WHERE undoes = ?1",
        [id],
    )
    .map(drop)
}

/// Ends a change that cannot be made. If the server did none of it, that takes any that was to undo it
/// along, and gives those. Otherwise they are still to be made, for the part that was done. It is kept
/// as one that is done, or its Undo would not know what little there is to take back.
pub async fn give_up_change(
    db: &Db,
    account_id: &AccountId,
    id: i64,
) -> Result<Vec<i64>, StoreError> {
    let account_id = account_id.clone();

    db.write(Lane::Foreground, SAVE, move |transaction, now| {
        if is_untouched(transaction, &account_id, id)? {
            execute(
                transaction,
                "UPDATE mail_changes SET message_ids = '[]' WHERE id = ?1",
                [id],
            )?;
        } else {
            stand_alone(transaction, id)?;
        }

        let undoing: Vec<i64> = query_all(
            transaction,
            "SELECT id FROM mail_changes WHERE undoes = ?1",
            params![id],
            |row| row.get(0),
        )?;

        for id in &undoing {
            delete(transaction, *id)?;
        }

        execute(
            transaction,
            "UPDATE mail_changes SET done_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;

        Ok(undoing)
    })
    .await
}

/// Whether nothing came of a change that failed. It was never asked for, or refused the first time it was asked for, and
/// what it was to move is where it was: the cache takes in what a failed change did.
fn is_untouched(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    id: i64,
) -> rusqlite::Result<bool> {
    let Some((change, _)) = load_all(transaction, account_id)?
        .into_iter()
        .find(|(change, _)| change.id == id)
    else {
        return Ok(false);
    };

    if change.attempts == 0 {
        return Ok(true);
    }

    // Flags and labels can change without a copy moving. Setting them back twice does no harm.
    if change.attempts > 1
        || matches!(
            change.action,
            ThreadAction::SetLabel { .. } | ThreadAction::SetRead { .. }
        )
    {
        return Ok(false);
    }

    let now: HashSet<KnownCopy> = copies_of_messages(transaction, account_id, change.message_ids)?
        .iter()
        .map(KnownCopy::from)
        .collect();

    Ok(change.copies.into_iter().collect::<HashSet<_>>() == now)
}

/// Forgets the account's changes that are done. At the start: no Undo outlives a restart.
pub async fn forget_done_changes(db: &Db, account_id: &AccountId) -> Result<(), StoreError> {
    let account_id = account_id.clone();

    db.write(Lane::Foreground, SAVE, move |transaction, _| {
        execute(
            transaction,
            "DELETE FROM mail_changes WHERE account_id = ?1 AND done_at IS NOT NULL",
            [account_id.as_str()],
        )
        .map(drop)
    })
    .await
}

fn delete(transaction: &Transaction<'_>, id: i64) -> rusqlite::Result<()> {
    execute(
        transaction,
        "DELETE FROM mail_changes WHERE id = ?1",
        params![id],
    )
    .map(drop)
}

/// The read state a conversation is waiting to get, which is ahead of the cached one.
pub async fn read_state_to_come(db: &Db, key: &ThreadKey) -> Result<Option<bool>, StoreError> {
    let changes = list_changes(db, &key.account_id).await?;

    Ok(changes
        .iter()
        .rev()
        .filter(|change| change.thread_ids.contains(&key.thread_id))
        .find_map(|change| match change.action {
            ThreadAction::SetRead { read } => Some(read),
            _ => None,
        }))
}
