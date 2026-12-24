//! Which messages still need a body, and saving the bodies that were fetched.

use std::collections::HashMap;

use kisa_contracts::EpochMs;
use kisa_mail::ids::{AccountId, MessageId, ThreadId};
use kisa_mail::store::{
    BodyCandidate, BodyCandidateQuery, DialectKind, MessageBodies, ThreadChanges,
};
use rusqlite::{Connection, OptionalExtension, Params, Transaction, params};

use crate::message_content::{BodyContext, MAIL_BODY_SCHEMA_VERSION, PreparedBody, prepare_body};
use crate::projections::recompute_threads;
use crate::sql::{Count, Decimal, ID_CHUNK_SIZE, Id, Json, execute, query_all, to_json};

// ---------------------------------------------------------------- What to fetch

/// Messages of the queue `$queue` describes, newest first, each with one copy to fetch it from.
///
/// A message can have a copy in several mailboxes, each under its own UID, and a body is fetched by
/// the mailbox and UID of one of them. SQLite reads a bare column from the row that holds the
/// aggregate's minimum, so `mailbox_path`, `uid_validity` and `uid` name the same copy. That only
/// holds while `min(uid)` is the query's sole min or max.
///
/// The messages are chosen first and their copies looked up by message: CROSS JOIN keeps SQLite
/// from starting at the account's copies instead, which reads every copy in the mailbox to find a
/// handful. They are grouped by the copy's message id: grouped by the message's own, SQLite walks
/// every message in the account in key order to save sorting a few.
macro_rules! with_copies {
    ($queue:literal, $limit:literal) => {
        concat!(
            "SELECT l.mailbox_path, queued.message_id, queued.received_at, queued.size,
               min(l.uid), l.uid_validity
             FROM (
               SELECT account_id, message_id, received_at, size FROM mail_messages
               WHERE ",
            $queue,
            " AND EXISTS (
                 SELECT 1 FROM mail_message_locations
                 WHERE mail_message_locations.account_id = mail_messages.account_id
                   AND mail_message_locations.message_id = mail_messages.message_id
               )
               ORDER BY received_at DESC ",
            $limit,
            "
             ) AS queued CROSS JOIN mail_message_locations l
             WHERE l.account_id = queued.account_id AND l.message_id = queued.message_id
             GROUP BY l.message_id
             ORDER BY queued.received_at DESC"
        )
    };
}

/// Walks the body queue index newest first and stops at the limit, or looks up just the messages
/// that are named.
pub(super) fn candidates(
    connection: &Connection,
    account_id: &AccountId,
    query: &BodyCandidateQuery,
) -> rusqlite::Result<Vec<BodyCandidate>> {
    let received_after = query.received_after.unwrap_or(EpochMs::MIN);

    match &query.message_ids {
        None => read_candidates(
            connection,
            with_copies!(
                "account_id = ?1 AND body_state = 'none' AND received_at >= ?2",
                "LIMIT ?3"
            ),
            params![account_id.as_str(), received_after, query.limit],
        ),
        // The unary plus keeps SQLite from scanning the body queue for a few arrivals.
        Some(ids) => read_candidates(
            connection,
            with_copies!(
                "account_id = ?1 AND message_id IN (SELECT value FROM json_each(?4))
                   AND +body_state = 'none' AND received_at >= ?2",
                "LIMIT ?3"
            ),
            params![
                account_id.as_str(),
                received_after,
                query.limit,
                to_json(ids)
            ],
        ),
    }
}

/// A conversation's messages without a body, those whose body once failed among them: opening it
/// tries them again.
pub(super) fn thread_candidates(
    connection: &Connection,
    account_id: &AccountId,
    thread_id: &ThreadId,
) -> rusqlite::Result<Vec<BodyCandidate>> {
    read_candidates(
        connection,
        // The unary plus keeps SQLite from walking the account's whole body queue for one
        // conversation's few messages.
        with_copies!(
            "account_id = ?1 AND thread_id = ?2 AND +body_state IN ('none', 'failed')",
            ""
        ),
        params![account_id.as_str(), thread_id.as_str()],
    )
}

fn read_candidates(
    connection: &Connection,
    sql: &str,
    params: impl Params,
) -> rusqlite::Result<Vec<BodyCandidate>> {
    let rows = query_all(connection, sql, params, |row| {
        // A copy whose UIDVALIDITY cannot be read is left out: without it nothing may be asked of
        // the server by its UID.
        let Some(uid_validity) = row.get::<_, Decimal>(5)?.0 else {
            return Ok(None);
        };

        Ok(Some(BodyCandidate {
            mailbox_path: row.get(0)?,
            message_id: row.get::<_, Id<_>>(1)?.0,
            received_at: row.get(2)?,
            size: row.get::<_, Count>(3)?.0,
            uid: row.get(4)?,
            uid_validity,
        }))
    })?;

    Ok(rows.into_iter().flatten().collect())
}

// ---------------------------------------------------------------- Saving

/// What preparing a batch of bodies needs from the cache.
pub(super) struct Known {
    dialect: DialectKind,
    /// The sender's address and the subject of each message still cached.
    messages: HashMap<MessageId, (String, String)>,
}

impl Known {
    pub(super) fn load(
        connection: &Connection,
        account_id: &AccountId,
        message_ids: &[MessageId],
    ) -> rusqlite::Result<Self> {
        let dialect: Option<String> = connection
            .prepare_cached("SELECT dialect FROM mail_accounts WHERE account_id = ?1")?
            .query_row([account_id.as_str()], |row| row.get(0))
            .optional()?;
        let mut messages = HashMap::new();

        for ids in message_ids.chunks(ID_CHUNK_SIZE) {
            messages.extend(query_all(
                connection,
                "SELECT message_id, from_address, subject FROM mail_messages
                 WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
                params![account_id.as_str(), to_json(ids)],
                |row| Ok((row.get::<_, Id<_>>(0)?.0, (row.get(1)?, row.get(2)?))),
            )?);
        }

        Ok(Self {
            dialect: dialect
                .and_then(|dialect| DialectKind::parse(&dialect))
                .unwrap_or(DialectKind::Generic),
            messages,
        })
    }

    /// Leaves out the bodies of messages that are no longer cached.
    pub(super) fn prepare(&self, bodies: Vec<MessageBodies>) -> Vec<PreparedBody> {
        bodies
            .into_iter()
            .filter_map(|body| {
                let (from_address, subject) = self.messages.get(&body.message_id)?;
                let context = BodyContext {
                    dialect: self.dialect,
                    from_address,
                    subject,
                };

                Some(prepare_body(body, &context))
            })
            .collect()
    }
}

pub(super) fn save(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    prepared: &[PreparedBody],
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let mut threads = Vec::new();

    // One at a time: bytes cannot travel in JSON, and a message named twice keeps its last body.
    for body in prepared {
        // A concurrent removal can leave a prepared body with no message to give it to.
        if let Some(thread_id) = save_body(transaction, account_id, body, now)? {
            save_code(transaction, account_id, body)?;
            threads.push(thread_id);
        }
    }

    recompute_threads(transaction, account_id, threads, now)
}

/// Sets a message's body columns and gives its conversation, or `None` when it is gone.
fn save_body(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    body: &PreparedBody,
    now: EpochMs,
) -> rusqlite::Result<Option<ThreadId>> {
    let content = body.content.as_ref();

    transaction
        .prepare_cached(
            "UPDATE mail_messages
             SET attachments = ?3, body_html = ?4, body_state = ?5, body_text = ?6,
               has_attachments = ?7, has_blocked_remote_images = ?8, headers = ?9,
               schema_version = ?10, sender_authenticated = ?11, snippet = ?12, updated_at = ?13
             WHERE account_id = ?1 AND message_id = ?2
             RETURNING thread_id",
        )?
        .query_row(
            params![
                account_id.as_str(),
                body.message_id.as_str(),
                content.map(|content| Json(&content.attachments)),
                content.and_then(|content| content.html.as_deref()),
                if content.is_some() { "ready" } else { "failed" },
                content.map(|content| &content.text),
                content.is_some_and(|content| content.has_attachments()),
                content.is_some_and(|content| content.has_blocked_remote_images),
                Json(&body.headers),
                MAIL_BODY_SCHEMA_VERSION,
                content.is_some_and(|content| content.sender_authenticated),
                content.map_or("", |content| &content.snippet),
                now,
            ],
            |row| Ok(row.get::<_, Id<_>>(0)?.0),
        )
        .optional()
}

/// Replaces where the message's one-time code is, in the transaction of the body it points into.
fn save_code(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    body: &PreparedBody,
) -> rusqlite::Result<()> {
    execute(
        transaction,
        "DELETE FROM mail_body_codes WHERE account_id = ?1 AND message_id = ?2",
        params![account_id.as_str(), body.message_id.as_str()],
    )?;

    let offset = body
        .content
        .as_ref()
        .and_then(|content| content.code_offset);

    // Offsets are found only in short texts.
    if let Some(offset) = offset.and_then(|offset| i64::try_from(offset).ok()) {
        execute(
            transaction,
            "INSERT INTO mail_body_codes (account_id, message_id, offset) VALUES (?1, ?2, ?3)",
            params![account_id.as_str(), body.message_id.as_str(), offset],
        )?;
    }

    Ok(())
}
