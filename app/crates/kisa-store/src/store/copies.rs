//! Copies of messages on the server, and the messages left without any.

use kisa_contracts::EpochMs;
use kisa_mail::ids::{AccountId, MessageId, ThreadId, Uid};
use kisa_mail::store::{MailboxCounts, StoredAttachment, ThreadChanges, ThreadLocation};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use crate::message_content::StoredMailAttachment;
use crate::projections::{
    ThreadsOf, recompute_from_messages, recompute_messages, recompute_threads, unique,
};
use crate::sql::{Decimal, ID_CHUNK_SIZE, Id, Json, execute, query_all, to_json};

// ---------------------------------------------------------------- Reading

pub(super) fn uids(
    connection: &Connection,
    account_id: &AccountId,
    path: &str,
    from: Option<Uid>,
) -> rusqlite::Result<Vec<Uid>> {
    query_all(
        connection,
        "SELECT uid FROM mail_message_locations
         WHERE account_id = ?1 AND mailbox_path = ?2 AND uid >= ?3",
        params![account_id.as_str(), path, from.unwrap_or(0)],
        |row| row.get(0),
    )
}

/// Unread as the dialect files it, on each copy's own labels.
pub(super) fn counts(
    connection: &Connection,
    account_id: &AccountId,
    path: &str,
) -> rusqlite::Result<MailboxCounts> {
    connection
        .prepare_cached(
            "SELECT count(*), coalesce(sum(EXISTS (
               SELECT 1 FROM json_each(mail_message_locations.label_ids) AS copy_label
               WHERE copy_label.value = 'UNREAD'
             )), 0)
             FROM mail_message_locations WHERE account_id = ?1 AND mailbox_path = ?2",
        )?
        .query_row(params![account_id.as_str(), path], |row| {
            Ok(MailboxCounts {
                copies: row.get(0)?,
                unread: row.get(1)?,
            })
        })
}

/// Walks the primary key down from `below`, so the cost is `count` rows however large the mailbox
/// is.
pub(super) fn uid_window_start(
    connection: &Connection,
    account_id: &AccountId,
    path: &str,
    below: Uid,
    count: u32,
) -> rusqlite::Result<Option<Uid>> {
    connection
        .prepare_cached(
            "SELECT min(uid) FROM (
               SELECT uid FROM mail_message_locations
               WHERE account_id = ?1 AND mailbox_path = ?2 AND uid < ?3
               ORDER BY uid DESC LIMIT ?4
             )",
        )?
        .query_row(params![account_id.as_str(), path, below, count], |row| {
            row.get(0)
        })
}

pub(super) fn of_threads(
    connection: &Connection,
    account_id: &AccountId,
    thread_ids: Vec<ThreadId>,
) -> rusqlite::Result<Vec<ThreadLocation>> {
    // Threads first, then their copies: CROSS JOIN keeps SQLite from starting at the account's
    // copies instead, which reads every one to find a handful.
    locations(
        connection,
        "SELECT l.flags, l.label_ids, l.mailbox_path, l.message_id, m.thread_id, l.uid,
           l.uid_validity
         FROM mail_messages m CROSS JOIN mail_message_locations l
         WHERE m.account_id = ?1 AND m.thread_id IN (SELECT value FROM json_each(?2))
           AND l.account_id = m.account_id AND l.message_id = m.message_id",
        account_id,
        unique(thread_ids),
    )
}

pub(crate) fn of_messages(
    connection: &Connection,
    account_id: &AccountId,
    message_ids: Vec<MessageId>,
) -> rusqlite::Result<Vec<ThreadLocation>> {
    locations(
        connection,
        "SELECT l.flags, l.label_ids, l.mailbox_path, l.message_id, m.thread_id, l.uid,
           l.uid_validity
         FROM mail_messages m CROSS JOIN mail_message_locations l
         WHERE m.account_id = ?1 AND m.message_id IN (SELECT value FROM json_each(?2))
           AND l.account_id = m.account_id AND l.message_id = m.message_id",
        account_id,
        unique(message_ids),
    )
}

fn locations<T: Serialize>(
    connection: &Connection,
    sql: &str,
    account_id: &AccountId,
    ids: Vec<T>,
) -> rusqlite::Result<Vec<ThreadLocation>> {
    let mut locations = Vec::new();

    for ids in ids.chunks(ID_CHUNK_SIZE) {
        let rows = query_all(
            connection,
            sql,
            params![account_id.as_str(), to_json(ids)],
            |row| {
                // Without it nothing may be asked of the server by this UID.
                let Some(uid_validity) = row.get::<_, Decimal>(6)?.0 else {
                    return Ok(None);
                };

                Ok(Some(ThreadLocation {
                    flags: row.get::<_, Json<_>>(0)?.0,
                    label_ids: row.get::<_, Json<_>>(1)?.0,
                    mailbox_path: row.get(2)?,
                    message_id: row.get::<_, Id<_>>(3)?.0,
                    thread_id: row.get::<_, Id<_>>(4)?.0,
                    uid: row.get(5)?,
                    uid_validity,
                }))
            },
        )?;
        locations.extend(rows.into_iter().flatten());
    }

    Ok(locations)
}

pub(super) fn find_attachment(
    connection: &Connection,
    account_id: &AccountId,
    message_id: &MessageId,
    section: &str,
) -> rusqlite::Result<Option<StoredAttachment>> {
    let key = params![account_id.as_str(), message_id.as_str()];
    let attachments: Option<Option<Json<Vec<StoredMailAttachment>>>> = connection
        .prepare_cached(
            "SELECT attachments FROM mail_messages WHERE account_id = ?1 AND message_id = ?2",
        )?
        .query_row(key, |row| row.get(0))
        .optional()?;
    let Some(attachment) = attachments
        .flatten()
        .and_then(|list| list.0.into_iter().find(|one| one.section == section))
    else {
        return Ok(None);
    };
    let copy = connection
        .prepare_cached(
            "SELECT mailbox_path, uid, uid_validity FROM mail_message_locations
             WHERE account_id = ?1 AND message_id = ?2 LIMIT 1",
        )?
        .query_row(key, |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, Decimal>(2)?.0))
        })
        .optional()?;
    let Some((mailbox_path, uid, Some(uid_validity))) = copy else {
        return Ok(None);
    };

    Ok(Some(StoredAttachment {
        encoding: attachment.encoding,
        filename: attachment.filename,
        mailbox_path,
        media_type: attachment.media_type,
        section: attachment.section,
        size: attachment.size,
        uid,
        uid_validity,
    }))
}

// ---------------------------------------------------------------- Removing

pub(super) fn remove(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    path: &str,
    uids: &[Uid],
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let mut affected: Vec<MessageId> = Vec::new();

    for uids in uids.chunks(ID_CHUNK_SIZE) {
        let uids = to_json(uids);
        affected.append(&mut query_all(
            transaction,
            "SELECT message_id FROM mail_message_locations
             WHERE account_id = ?1 AND mailbox_path = ?2
               AND uid IN (SELECT value FROM json_each(?3))",
            params![account_id.as_str(), path, uids],
            |row| Ok(row.get::<_, Id<_>>(0)?.0),
        )?);
        execute(
            transaction,
            "DELETE FROM mail_message_locations
             WHERE account_id = ?1 AND mailbox_path = ?2
               AND uid IN (SELECT value FROM json_each(?3))",
            params![account_id.as_str(), path, uids],
        )?;
    }

    recompute_from_messages(transaction, account_id, affected, Vec::new(), now)
}

type Orphan = (MessageId, ThreadId);

/// A message's own columns are named in full, since the copies have columns of the same names.
macro_rules! select_orphans {
    ($($among:literal)?) => {
        concat!(
            "SELECT message_id, thread_id FROM mail_messages WHERE account_id = ?1",
            $($among,)?
            " AND NOT EXISTS (
               SELECT 1 FROM mail_message_locations
               WHERE mail_message_locations.account_id = mail_messages.account_id
                 AND mail_message_locations.message_id = mail_messages.message_id
             )"
        )
    };
}

fn read_orphan(row: &rusqlite::Row<'_>) -> rusqlite::Result<Orphan> {
    Ok((row.get::<_, Id<_>>(0)?.0, row.get::<_, Id<_>>(1)?.0))
}

pub(super) fn collect_orphans(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    // A copy below an unfinished skeleton floor is not cached yet, so a message without a copy may
    // only be waiting for the walk (after a UIDVALIDITY reset, for example). Deleting it then would
    // throw away its body.
    let is_unfinished = transaction
        .prepare_cached(
            "SELECT 1 FROM mail_mailboxes
             WHERE account_id = ?1 AND synced = 1 AND (skeleton_floor IS NULL OR skeleton_floor > 1)
             LIMIT 1",
        )?
        .exists([account_id.as_str()])?;

    if is_unfinished {
        return Ok(ThreadChanges::default());
    }

    let orphans = query_all(
        transaction,
        select_orphans!(),
        [account_id.as_str()],
        read_orphan,
    )?;

    delete_messages(transaction, account_id, orphans, now)
}

pub(super) fn delete_messages_without_copies(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    message_ids: Vec<MessageId>,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let mut orphans = Vec::new();

    for ids in unique(message_ids).chunks(ID_CHUNK_SIZE) {
        orphans.append(&mut query_all(
            transaction,
            select_orphans!(" AND message_id IN (SELECT value FROM json_each(?2))"),
            params![account_id.as_str(), to_json(ids)],
            read_orphan,
        )?);
    }

    delete_messages(transaction, account_id, orphans, now)
}

fn delete_messages(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    orphans: Vec<Orphan>,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let (message_ids, thread_ids): (Vec<MessageId>, Vec<ThreadId>) = orphans.into_iter().unzip();

    for ids in message_ids.chunks(ID_CHUNK_SIZE) {
        let ids = to_json(ids);
        execute(
            transaction,
            "DELETE FROM mail_messages
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), ids],
        )?;
        // A message's kept inline images leave with it.
        execute(
            transaction,
            "DELETE FROM mail_inline_images
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), ids],
        )?;
    }

    recompute_threads(transaction, account_id, thread_ids, now)
}

// ---------------------------------------------------------------- Listing again

/// SQL for whether the message of the row being read carries a label.
macro_rules! message_has {
    ($label:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM json_each(mail_messages.label_ids) AS message_label
               WHERE message_label.value = '",
            $label,
            "')"
        )
    };
}

/// From the rows under Trash or Spam to their messages. Left to itself SQLite reads every row of
/// the account to find them, so the index and the order of the join are both stated, and what files
/// the row is a literal, not a parameter.
macro_rules! hidden_under {
    ($index:literal, $filed:literal, $($listed_elsewhere:expr),+) => {
        concat!(
            "SELECT DISTINCT mail_threads.thread_id
             FROM mail_threads INDEXED BY ", $index, " CROSS JOIN mail_messages
             WHERE ", $filed, " AND mail_threads.account_id = ?1
               AND mail_messages.account_id = mail_threads.account_id
               AND mail_messages.thread_id = mail_threads.thread_id
               AND ", $($listed_elsewhere),+
        )
    };
}

pub(super) fn relist_hidden(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    // A message once carried the labels of every copy, so one with a copy in Trash or Spam and
    // another elsewhere may still be filed with the discarded one. No row under Trash leads to it
    // when other mail lists its conversation, so these are found from the copies in Trash and Spam,
    // and only those the rule labels otherwise are written.
    let beside_discarded = query_all(
        transaction,
        "SELECT DISTINCT mail_message_locations.message_id
         FROM mail_mailboxes CROSS JOIN mail_message_locations
         WHERE mail_mailboxes.account_id = ?1 AND mail_mailboxes.role IN ('junk', 'trash')
           AND mail_message_locations.account_id = mail_mailboxes.account_id
           AND mail_message_locations.mailbox_path = mail_mailboxes.path
           AND EXISTS (
             SELECT 1 FROM mail_message_locations AS other
             WHERE other.account_id = mail_message_locations.account_id
               AND other.message_id = mail_message_locations.message_id
               AND other.mailbox_path <> mail_message_locations.mailbox_path
           )",
        [account_id.as_str()],
        |row| Ok(row.get::<_, Id<_>>(0)?.0),
    )?;
    let mut hidden = recompute_messages(
        transaction,
        account_id,
        beside_discarded,
        now,
        ThreadsOf::Relabelled,
    )?;

    for sql in [
        hidden_under!(
            "mail_threads_trash_idx",
            "mail_threads.is_in_trash = 1",
            "NOT ",
            message_has!("TRASH")
        ),
        hidden_under!(
            "mail_threads_spam_idx",
            "mail_threads.is_in_spam = 1",
            message_has!("INBOX"),
            " AND NOT ",
            message_has!("SPAM"),
            " AND NOT ",
            message_has!("TRASH")
        ),
    ] {
        hidden.append(&mut query_all(
            transaction,
            sql,
            [account_id.as_str()],
            |row| Ok(row.get::<_, Id<_>>(0)?.0),
        )?);
    }

    recompute_threads(transaction, account_id, hidden, now)
}
