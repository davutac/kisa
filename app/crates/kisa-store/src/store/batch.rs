//! A batch of a mailbox's mail: metadata, copies, and the progress they cover.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use kisa_contracts::EpochMs;
use kisa_mail::ids::{AccountId, LabelId, MessageId, SystemLabel, ThreadId, Uid};
use kisa_mail::listing::Labelled;
use kisa_mail::store::{
    MailboxBatch, MailboxProgress, MessageHeader, MessageMetadata, ThreadChanges,
};
use rusqlite::{Transaction, params};
use serde::Serialize;

use super::mailboxes::save_progress;
use crate::message_content::validate_otp_headers;
use crate::projections::{recompute_from_messages, sort_labels, unique};
use crate::sql::{Decimal, ID_CHUNK_SIZE, Id, Json, execute, query_all, to_json, upsert};

/// What a skeleton write sets of a new row of `mail_messages`, each field named as its column.
#[derive(Serialize)]
struct MessageRow<'a> {
    account_id: &'a AccountId,
    bcc_addresses: Json<&'a [String]>,
    cc_addresses: Json<&'a [String]>,
    first_reference: Option<&'a str>,
    from_address: &'a str,
    from_name: Option<&'a str>,
    headers: Option<Json<Vec<MessageHeader>>>,
    in_reply_to: Option<&'a str>,
    is_draft: bool,
    is_starred: bool,
    is_unread: bool,
    label_ids: Json<Vec<LabelId>>,
    message_id: &'a MessageId,
    received_at: EpochMs,
    reply_to_address: Option<&'a str>,
    rfc822_message_id: Option<&'a str>,
    sent_at: Option<EpochMs>,
    size: u64,
    subject: &'a str,
    thread_id: &'a ThreadId,
    to_addresses: Json<&'a [String]>,
    updated_at: EpochMs,
}

/// Of a row already there it changes only the metadata. Bodies are not named at all. Labels follow
/// the copies, and are only seeded here. Another copy must never replace the full headers a body
/// brought.
///
/// An upsert, never `INSERT OR REPLACE`: that would give the row a new rowid, which is what the
/// full-text index knows it by, and take its one-time code with it.
static SAVE_MESSAGES: LazyLock<String> = LazyLock::new(|| {
    upsert(
        "mail_messages",
        &["account_id", "message_id"],
        &[
            "bcc_addresses",
            "cc_addresses",
            "first_reference",
            "from_address",
            "from_name",
            "in_reply_to",
            "received_at",
            "reply_to_address",
            "rfc822_message_id",
            "sent_at",
            "size",
            "subject",
            "thread_id",
            "to_addresses",
            "updated_at",
        ],
        &[
            "headers",
            "is_draft",
            "is_starred",
            "is_unread",
            "label_ids",
        ],
    )
});

/// A row of `mail_message_locations`, each field named as its column.
#[derive(Serialize)]
struct LocationRow<'a> {
    account_id: &'a AccountId,
    flags: Json<&'a [String]>,
    label_ids: Json<Vec<LabelId>>,
    mailbox_path: &'a str,
    message_id: &'a MessageId,
    modseq: Decimal,
    uid: Uid,
    uid_validity: Decimal,
    updated_at: EpochMs,
}

static SAVE_LOCATIONS: LazyLock<String> = LazyLock::new(|| {
    upsert(
        "mail_message_locations",
        &["account_id", "mailbox_path", "uid"],
        &[
            "flags",
            "label_ids",
            "message_id",
            "modseq",
            "uid_validity",
            "updated_at",
        ],
        &[],
    )
});

pub(super) fn apply(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    batch: &MailboxBatch,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let message_ids = unique(
        batch
            .messages
            .iter()
            .map(|message| message.message_id.clone()),
    );
    let mut known = HashSet::new();
    let mut previous_threads = Vec::new();

    for ids in message_ids.chunks(ID_CHUNK_SIZE) {
        for (message_id, thread_id) in query_all(
            transaction,
            "SELECT message_id, thread_id FROM mail_messages
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), to_json(ids)],
            |row| {
                Ok((
                    row.get::<_, Id<MessageId>>(0)?.0,
                    row.get::<_, Id<ThreadId>>(1)?.0,
                ))
            },
        )? {
            known.insert(message_id);
            previous_threads.push(thread_id);
        }
    }

    save_messages(transaction, account_id, batch, now)?;
    save_locations(transaction, account_id, batch, now)?;

    let changes = recompute_from_messages(
        transaction,
        account_id,
        batch
            .locations
            .iter()
            .map(|location| location.message_id.clone())
            .collect(),
        previous_threads,
        now,
    )?;
    save_progress(
        transaction,
        account_id,
        &batch.path,
        &MailboxProgress {
            uid_validity: Some(batch.uid_validity),
            ..batch.progress.clone()
        },
        now,
    )?;

    let mut arrived = message_ids;
    arrived.retain(|id| !known.contains(id));

    Ok(ThreadChanges { arrived, ..changes })
}

fn save_messages(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    batch: &MailboxBatch,
    now: EpochMs,
) -> rusqlite::Result<()> {
    if batch.messages.is_empty() {
        return Ok(());
    }

    let mut labels: HashMap<&MessageId, Vec<LabelId>> = HashMap::new();

    for location in &batch.locations {
        labels
            .entry(&location.message_id)
            .or_default()
            .extend_from_slice(&location.label_ids);
    }

    let rows: Vec<MessageRow<'_>> = batch
        .messages
        .iter()
        .map(|message| {
            let labels = labels.get(&message.message_id).cloned();

            message_row(
                account_id,
                message,
                sort_labels(labels.unwrap_or_default()),
                now,
            )
        })
        .collect();
    execute(transaction, &SAVE_MESSAGES, params![to_json(&rows)])?;

    Ok(())
}

fn message_row<'a>(
    account_id: &'a AccountId,
    message: &'a MessageMetadata,
    labels: Vec<LabelId>,
    now: EpochMs,
) -> MessageRow<'a> {
    MessageRow {
        account_id,
        bcc_addresses: Json(&message.bcc),
        cc_addresses: Json(&message.cc),
        first_reference: message.first_reference.as_deref(),
        from_address: &message.from.address,
        from_name: message.from.name.as_deref(),
        headers: message.otp_headers.clone().map(|mut headers| {
            validate_otp_headers(&mut headers);
            Json(headers)
        }),
        in_reply_to: message.in_reply_to.as_deref(),
        is_draft: labels.is_in(SystemLabel::Draft),
        is_starred: labels.is_in(SystemLabel::Starred),
        is_unread: labels.is_in(SystemLabel::Unread),
        label_ids: Json(labels),
        message_id: &message.message_id,
        received_at: message.received_at,
        reply_to_address: message.reply_to.as_deref(),
        rfc822_message_id: message.rfc822_message_id.as_deref(),
        sent_at: message.sent_at,
        size: message.size,
        subject: &message.subject,
        thread_id: &message.thread_id,
        to_addresses: Json(&message.to),
        updated_at: now,
    }
}

fn save_locations(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    batch: &MailboxBatch,
    now: EpochMs,
) -> rusqlite::Result<()> {
    if batch.locations.is_empty() {
        return Ok(());
    }

    let rows: Vec<LocationRow<'_>> = batch
        .locations
        .iter()
        .map(|location| LocationRow {
            account_id,
            flags: Json(&location.flags),
            label_ids: Json(sort_labels(location.label_ids.iter().cloned())),
            mailbox_path: &batch.path,
            message_id: &location.message_id,
            modseq: Decimal(location.modseq),
            uid: location.uid,
            uid_validity: Decimal(Some(batch.uid_validity)),
            updated_at: now,
        })
        .collect();
    execute(transaction, &SAVE_LOCATIONS, params![to_json(&rows)])?;

    Ok(())
}
