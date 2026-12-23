//! Accounts, their mailboxes and labels, and how far each mailbox is synced.

use std::collections::HashSet;
use std::sync::LazyLock;

use kisa_contracts::{AccountProvider, EpochMs, ServerSecurity};
use kisa_mail::ids::{AccountId, LabelId, MailboxRole, MessageId, SystemLabel, Uid};
use kisa_mail::session::ImapServer;
use kisa_mail::smtp::SmtpServer;
use kisa_mail::store::{
    DialectKind, LabelCursorUpdate, LabelRename, MailAccount, MailboxProgress, MailboxRecord,
    ThreadChanges, UserLabel,
};
use kisa_shared::label_color::seeded_label_color;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;

use crate::projections::recompute_from_messages;
use crate::sql::{Decimal, Id, execute, query_all, to_json, upsert};

// ---------------------------------------------------------------- Reading

/// A column that holds the fixed name of an enum's value.
struct Named<T>(T);

macro_rules! named_columns {
    ($($name:ident),+) => {$(
        impl FromSql for Named<$name> {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                $name::parse(value.as_str()?)
                    .map(Self)
                    .ok_or(FromSqlError::InvalidType)
            }
        }
    )+};
}

named_columns!(AccountProvider, DialectKind, ServerSecurity);

/// The account, without its sign-in, which only the credential code reads.
pub(super) fn account(
    connection: &Connection,
    account_id: &AccountId,
) -> rusqlite::Result<Option<MailAccount>> {
    connection
        .prepare_cached(
            "SELECT account_id, dialect, email, imap_host, imap_port, imap_security, provider,
               smtp_host, smtp_port, smtp_security, username
             FROM mail_accounts WHERE account_id = ?1",
        )?
        .query_row([account_id.as_str()], |row| {
            Ok(MailAccount {
                account_id: row.get::<_, Id<_>>(0)?.0,
                dialect: row.get::<_, Named<_>>(1)?.0,
                email: row.get(2)?,
                imap: ImapServer {
                    host: row.get(3)?,
                    port: row.get(4)?,
                    security: row.get::<_, Named<_>>(5)?.0,
                },
                provider: row.get::<_, Named<_>>(6)?.0,
                smtp: SmtpServer {
                    host: row.get(7)?,
                    port: row.get(8)?,
                    security: row.get::<_, Named<_>>(9)?.0,
                },
                username: row.get(10)?,
            })
        })
        .optional()
}

pub(super) fn all(
    connection: &Connection,
    account_id: &AccountId,
) -> rusqlite::Result<Vec<MailboxRecord>> {
    query_all(
        connection,
        "SELECT delimiter, flag_cursor, highest_modseq, label_cursor, message_count, path, role,
           selectable, skeleton_floor, synced, uid_next, uid_validity
         FROM mail_mailboxes WHERE account_id = ?1",
        [account_id.as_str()],
        |row| {
            let role: String = row.get(6)?;

            Ok(MailboxRecord {
                delimiter: row.get(0)?,
                flag_cursor: row.get(1)?,
                highest_modseq: row.get::<_, Decimal>(2)?.0,
                label_cursor: row.get(3)?,
                message_count: row.get(4)?,
                path: row.get(5)?,
                role: MailboxRole::parse(&role).unwrap_or(MailboxRole::None),
                selectable: row.get(7)?,
                skeleton_floor: row.get(8)?,
                synced: row.get(9)?,
                uid_next: row.get(10)?,
                uid_validity: row.get::<_, Decimal>(11)?.0,
            })
        },
    )
}

// ---------------------------------------------------------------- Progress

/// Saves what is known of a mailbox and keeps the rest.
pub(super) fn save_progress(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    path: &str,
    progress: &MailboxProgress,
    now: EpochMs,
) -> rusqlite::Result<()> {
    if *progress == MailboxProgress::default() {
        return Ok(());
    }

    let (sets_label_cursor, label_cursor): (bool, Option<Uid>) = match progress.label_cursor {
        LabelCursorUpdate::Keep => (false, None),
        LabelCursorUpdate::Clear => (true, None),
        LabelCursorUpdate::Set(uid) => (true, Some(uid)),
    };
    execute(
        transaction,
        "UPDATE mail_mailboxes
         SET flag_cursor = coalesce(?4, flag_cursor),
           highest_modseq = coalesce(?5, highest_modseq),
           label_cursor = CASE WHEN ?6 THEN ?7 ELSE label_cursor END,
           message_count = coalesce(?8, message_count),
           skeleton_floor = coalesce(?9, skeleton_floor),
           uid_next = coalesce(?10, uid_next),
           uid_validity = coalesce(?11, uid_validity),
           updated_at = ?3
         WHERE account_id = ?1 AND path = ?2",
        params![
            account_id.as_str(),
            path,
            now,
            progress.flag_cursor,
            Decimal(progress.highest_modseq),
            sets_label_cursor,
            label_cursor,
            progress.message_count,
            progress.skeleton_floor,
            progress.uid_next,
            Decimal(progress.uid_validity),
        ],
    )?;

    Ok(())
}

pub(super) fn reset(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    path: &str,
    progress: &MailboxProgress,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let affected = delete_copies(transaction, account_id, path)?;
    let changes = recompute_from_messages(transaction, account_id, affected, Vec::new(), now)?;

    // The old UIDs mean nothing now: the flag slices start over, and the walk reads every label
    // again anyway.
    execute(
        transaction,
        "UPDATE mail_mailboxes SET flag_cursor = NULL, label_cursor = NULL
         WHERE account_id = ?1 AND path = ?2",
        params![account_id.as_str(), path],
    )?;
    save_progress(transaction, account_id, path, progress, now)?;

    Ok(changes)
}

/// Deletes a mailbox's copies and gives the messages they belonged to.
fn delete_copies(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    path: &str,
) -> rusqlite::Result<Vec<MessageId>> {
    let affected = query_all(
        transaction,
        "SELECT message_id FROM mail_message_locations
         WHERE account_id = ?1 AND mailbox_path = ?2",
        params![account_id.as_str(), path],
        |row| Ok(row.get::<_, Id<_>>(0)?.0),
    )?;
    execute(
        transaction,
        "DELETE FROM mail_message_locations WHERE account_id = ?1 AND mailbox_path = ?2",
        params![account_id.as_str(), path],
    )?;

    Ok(affected)
}

// ---------------------------------------------------------------- The mailbox list

#[derive(Serialize)]
struct MailboxRow<'a> {
    account_id: &'a AccountId,
    delimiter: &'a str,
    path: &'a str,
    role: &'static str,
    selectable: bool,
    synced: bool,
    updated_at: EpochMs,
}

#[derive(Serialize)]
struct LabelRow<'a> {
    account_id: &'a AccountId,
    background_color: String,
    kind: &'static str,
    label_id: &'a str,
    mailbox_path: &'a str,
    name: &'a str,
    updated_at: EpochMs,
}

/// Progress is not named: a mailbox that is already known keeps what it has.
static SAVE_MAILBOXES: LazyLock<String> = LazyLock::new(|| {
    upsert(
        "mail_mailboxes",
        &["account_id", "path"],
        &["delimiter", "role", "selectable", "synced", "updated_at"],
        &[],
    )
});

/// A label gets its colour when first seen, and a colour already chosen survives a refresh of the
/// catalog.
static SAVE_LABELS: LazyLock<String> = LazyLock::new(|| {
    let mut sql = upsert(
        "mail_labels",
        &["account_id", "label_id"],
        &["mailbox_path", "name", "updated_at"],
        &["background_color", "kind"],
    );
    sql.push_str(
        ", background_color = coalesce(mail_labels.background_color, excluded.background_color)",
    );

    sql
});

pub(super) fn replace(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    mailboxes: &[MailboxRecord],
    labels: &[UserLabel],
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    add_system_labels(transaction, account_id, now)?;

    let listed: HashSet<&str> = mailboxes
        .iter()
        .map(|record| record.path.as_str())
        .collect();
    let mut gone: Vec<String> = query_all(
        transaction,
        "SELECT path FROM mail_mailboxes WHERE account_id = ?1",
        [account_id.as_str()],
        |row| row.get(0),
    )?;
    gone.retain(|path| !listed.contains(path.as_str()));
    let unsynced: Vec<&str> = mailboxes
        .iter()
        .filter(|record| !record.synced)
        .map(|record| record.path.as_str())
        .collect();

    let rows: Vec<MailboxRow<'_>> = mailboxes
        .iter()
        .map(|record| MailboxRow {
            account_id,
            delimiter: &record.delimiter,
            path: &record.path,
            role: record.role.as_str(),
            selectable: record.selectable,
            synced: record.synced,
            updated_at: now,
        })
        .collect();
    execute(transaction, &SAVE_MAILBOXES, params![to_json(&rows)])?;

    let mut affected = Vec::new();

    for path in gone
        .iter()
        .map(String::as_str)
        .chain(unsynced.iter().copied())
    {
        affected.append(&mut delete_copies(transaction, account_id, path)?);
    }

    execute(
        transaction,
        "DELETE FROM mail_mailboxes
         WHERE account_id = ?1 AND path IN (SELECT value FROM json_each(?2))",
        params![account_id.as_str(), to_json(&gone)],
    )?;
    // A mailbox the dialect stops reading starts over if it returns.
    execute(
        transaction,
        "UPDATE mail_mailboxes
         SET flag_cursor = NULL, highest_modseq = NULL, label_cursor = NULL, message_count = NULL,
           skeleton_floor = NULL, uid_next = NULL, uid_validity = NULL
         WHERE account_id = ?1 AND path IN (SELECT value FROM json_each(?2))",
        params![account_id.as_str(), to_json(&unsynced)],
    )?;
    replace_user_labels(transaction, account_id, labels, now)?;

    recompute_from_messages(transaction, account_id, affected, Vec::new(), now)
}

fn add_system_labels(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    now: EpochMs,
) -> rusqlite::Result<()> {
    for label in SystemLabel::ALL {
        // Their names are their ids; the UI localizes them.
        execute(
            transaction,
            "INSERT INTO mail_labels (account_id, kind, label_id, name, updated_at)
             VALUES (?1, 'system', ?2, ?2, ?3) ON CONFLICT DO NOTHING",
            params![account_id.as_str(), label.as_str(), now],
        )?;
    }

    Ok(())
}

fn replace_user_labels(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    labels: &[UserLabel],
    now: EpochMs,
) -> rusqlite::Result<()> {
    let ids: Vec<&LabelId> = labels.iter().map(|label| &label.id).collect();
    execute(
        transaction,
        "DELETE FROM mail_labels
         WHERE account_id = ?1 AND kind = 'user'
           AND label_id NOT IN (SELECT value FROM json_each(?2))",
        params![account_id.as_str(), to_json(&ids)],
    )?;

    let rows: Vec<LabelRow<'_>> = labels
        .iter()
        .map(|label| LabelRow {
            account_id,
            background_color: seeded_label_color(&label.name).as_str().to_owned(),
            kind: "user",
            label_id: label.id.as_str(),
            mailbox_path: &label.path,
            name: &label.name,
            updated_at: now,
        })
        .collect();
    execute(transaction, &SAVE_LABELS, params![to_json(&rows)])?;

    Ok(())
}

// ---------------------------------------------------------------- Labels

pub(super) fn remove_label(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    label_id: &LabelId,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let labelled = query_all(
        transaction,
        "SELECT DISTINCT message_id FROM mail_message_locations
         WHERE account_id = ?1
           AND EXISTS (SELECT 1 FROM json_each(mail_message_locations.label_ids) WHERE value = ?2)",
        params![account_id.as_str(), label_id.as_str()],
        |row| Ok(row.get::<_, Id<_>>(0)?.0),
    )?;
    execute(
        transaction,
        "UPDATE mail_message_locations
         SET label_ids = (
             SELECT json_group_array(value) FROM json_each(mail_message_locations.label_ids)
             WHERE NOT (value = ?2)
           ), updated_at = ?3
         WHERE account_id = ?1
           AND EXISTS (SELECT 1 FROM json_each(mail_message_locations.label_ids) WHERE value = ?2)",
        params![account_id.as_str(), label_id.as_str(), now],
    )?;
    execute(
        transaction,
        "DELETE FROM mail_labels WHERE account_id = ?1 AND label_id = ?2",
        params![account_id.as_str(), label_id.as_str()],
    )?;

    recompute_from_messages(transaction, account_id, labelled, Vec::new(), now)
}

/// SQL for whether a value is `?from` or nested under it, `?under` being `?from` and a separator.
/// `substr` rather than LIKE, which a `%` or `_` in a folder's name would confuse.
macro_rules! at_or_under {
    ($value:literal, $from:literal, $under:literal) => {
        concat!(
            "(",
            $value,
            " = ",
            $from,
            " OR substr(",
            $value,
            ", 1, length(",
            $under,
            ")) = ",
            $under,
            ")"
        )
    };
}

/// SQL for a value with its leading `?from` replaced by `?to`, counted in SQLite's characters.
macro_rules! replace_prefix {
    ($value:literal, $from:literal, $to:literal) => {
        concat!($to, " || substr(", $value, ", length(", $from, ") + 1)")
    };
}

pub(super) fn rename_label(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    rename: &LabelRename,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let separator = match rename.delimiter.as_str() {
        "" => "/",
        delimiter => delimiter,
    };
    let account = account_id.as_str();
    let (from_path, to_path) = (&rename.from.path, &rename.to.path);
    let (from_id, to_id) = (rename.from.id.as_str(), rename.to.id.as_str());
    let under_path = format!("{from_path}{separator}");
    let under_id = format!("{from_id}/");

    let labelled = query_all(
        transaction,
        concat!(
            "SELECT DISTINCT message_id FROM mail_message_locations
             WHERE account_id = ?1 AND EXISTS (
               SELECT 1 FROM json_each(mail_message_locations.label_ids) WHERE ",
            at_or_under!("value", "?2", "?3"),
            ")"
        ),
        params![account, from_id, under_id],
        |row| Ok(row.get::<_, Id<_>>(0)?.0),
    )?;
    execute(
        transaction,
        concat!(
            "UPDATE mail_mailboxes SET path = ",
            replace_prefix!("path", "?2", "?4"),
            ", updated_at = ?5 WHERE account_id = ?1 AND ",
            at_or_under!("path", "?2", "?3")
        ),
        params![account, from_path, under_path, to_path, now],
    )?;
    execute(
        transaction,
        concat!(
            "UPDATE mail_message_locations SET mailbox_path = ",
            replace_prefix!("mailbox_path", "?2", "?4"),
            " WHERE account_id = ?1 AND ",
            at_or_under!("mailbox_path", "?2", "?3")
        ),
        params![account, from_path, under_path, to_path],
    )?;
    execute(
        transaction,
        concat!(
            "UPDATE mail_message_locations SET label_ids = (
               SELECT json_group_array(CASE WHEN ",
            at_or_under!("value", "?2", "?3"),
            " THEN ",
            replace_prefix!("value", "?2", "?4"),
            " ELSE value END) FROM json_each(mail_message_locations.label_ids)
             ), updated_at = ?5
             WHERE account_id = ?1 AND EXISTS (
               SELECT 1 FROM json_each(mail_message_locations.label_ids) WHERE ",
            at_or_under!("value", "?2", "?3"),
            ")"
        ),
        params![account, from_id, under_id, to_id, now],
    )?;
    // Colours are kept on the label rows, so the rows move rather than being recreated by the next
    // catalog refresh.
    execute(
        transaction,
        concat!(
            "UPDATE mail_labels SET label_id = ",
            replace_prefix!("label_id", "?2", "?4"),
            ", mailbox_path = ",
            replace_prefix!("mailbox_path", "?5", "?6"),
            ", updated_at = ?7 WHERE account_id = ?1 AND kind = 'user' AND ",
            at_or_under!("label_id", "?2", "?3")
        ),
        params![account, from_id, under_id, to_id, from_path, to_path, now],
    )?;

    recompute_from_messages(transaction, account_id, labelled, Vec::new(), now)
}

// ---------------------------------------------------------------- Clearing

/// Deletes everything cached for an account. Its row in `mail_accounts`, with its sign-in, is not
/// this module's to delete.
pub(super) fn clear_account(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
) -> rusqlite::Result<()> {
    // Deleting message rows also clears their full-text entries (triggers) and their one-time
    // codes (foreign key).
    for sql in [
        "DELETE FROM mail_message_locations WHERE account_id = ?1",
        "DELETE FROM mail_messages WHERE account_id = ?1",
        "DELETE FROM mail_inline_images WHERE account_id = ?1",
        "DELETE FROM mail_threads WHERE account_id = ?1",
        "DELETE FROM mail_mailboxes WHERE account_id = ?1",
        "DELETE FROM mail_labels WHERE account_id = ?1",
    ] {
        execute(transaction, sql, [account_id.as_str()])?;
    }

    Ok(())
}
