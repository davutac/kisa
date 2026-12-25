//! What the worker that delivers scheduled mail reads and writes.
//!
//! A change that answers `false` found the message elsewhere: its account is gone, or another
//! attempt has it.

use kisa_contracts::{AttentionReason, DraftId, EpochMs, ScheduledKey};
use kisa_db::{Db, Lane, StoreError};
use rusqlite::{OptionalExtension, Transaction, params};
use uuid::Uuid;

use super::sends::reveal;
use super::{State, Status, enter, load};
use crate::drafts::StoredDraft;
use crate::sql::{Id, execute, query_all, to_json};

const CHANGE: &str = "Could not update scheduled email";
const LOAD: &str = "Could not load due scheduled email";

/// A due message one attempt has to itself. Nothing of it has been sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Claimed {
    /// Earlier attempts to hand it to a server since the user last decided when to send it.
    pub attempt_count: u32,
    pub attempt_id: String,
    /// With its conversation, if it is a reply.
    pub draft: StoredDraft,
    pub is_on_its_way: bool,
    pub key: ScheduledKey,
    /// Since when servers have kept putting it off.
    pub rate_limit_started_at: Option<EpochMs>,
    pub rfc_message_id: String,
}

/// A message handed to a server whose answer is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unanswered {
    pub key: ScheduledKey,
    /// `None` if it cannot be read, and then nothing can be looked for.
    pub rfc_message_id: Option<String>,
}

/// What was due longest.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one exists at a time, on its way to the attempt"
)]
pub enum Claim {
    Message(Claimed),
    /// What is stored of it makes no sense. It is left to the user, so that it holds up no other.
    Unreadable(ScheduledKey),
}

/// Takes the message that has been due longest and is none of `except`, which names drafts.
pub async fn claim_due(db: &Db, except: Vec<DraftId>) -> Result<Option<Claim>, StoreError> {
    db.write(Lane::Foreground, LOAD, move |transaction, now| {
        let Some(key) = next_due(transaction, &except, now)? else {
            return Ok(None);
        };
        let attempt_id = Uuid::new_v4().to_string();
        enter(
            transaction,
            &key,
            &[Status::Scheduled],
            None,
            State::preparing(&attempt_id),
            now,
        )?;

        let stored = match load(transaction, &key) {
            Ok(stored) => stored,
            // The database failed, and not the message.
            Err(error @ rusqlite::Error::SqliteFailure(..)) => return Err(error),
            Err(_) => {
                let state = State::attention(AttentionReason::MessageInvalid);
                enter(
                    transaction,
                    &key,
                    &[Status::Preparing],
                    Some(&attempt_id),
                    state,
                    now,
                )?;

                return Ok(Some(Claim::Unreadable(key)));
            }
        };

        Ok(stored.map(|stored| {
            Claim::Message(Claimed {
                attempt_count: stored.schedule.attempt_count,
                attempt_id,
                draft: stored.draft,
                is_on_its_way: stored.schedule.is_on_its_way,
                key,
                rate_limit_started_at: stored.schedule.rate_limit_started_at,
                rfc_message_id: stored.schedule.rfc_message_id,
            })
        }))
    })
    .await
}

fn next_due(
    transaction: &Transaction<'_>,
    except: &[DraftId],
    now: EpochMs,
) -> rusqlite::Result<Option<ScheduledKey>> {
    transaction
        .prepare_cached(
            "SELECT d.account_email, s.draft_id
             FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
             WHERE s.status = 'scheduled' AND s.next_attempt_at <= ?1
               AND d.account_email IS NOT NULL
               AND s.draft_id NOT IN (SELECT value FROM json_each(?2))
             ORDER BY s.next_attempt_at, s.scheduled_at, s.draft_id
             LIMIT 1",
        )?
        .query_row(params![now, to_json(except)], read_key)
        .optional()
}

pub(super) fn read_key(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledKey> {
    let Id(account_id) = row.get(0)?;
    let Id(draft_id) = row.get(1)?;

    Ok(ScheduledKey {
        account_id,
        draft_id,
    })
}

/// When the next message is due.
pub async fn next_attempt_at(db: &Db) -> Result<Option<EpochMs>, StoreError> {
    db.read(LOAD, |connection| {
        connection
            .prepare_cached(
                "SELECT min(next_attempt_at) FROM scheduled_messages WHERE status = 'scheduled'",
            )?
            .query_row([], |row| row.get(0))
    })
    .await
}

/// Every message whose outcome has to be looked for in sent mail.
pub async fn list_unanswered(db: &Db) -> Result<Vec<Unanswered>, StoreError> {
    db.read(LOAD, |connection| {
        let unanswered: Vec<Option<Unanswered>> = query_all(
            connection,
            "SELECT d.account_email, s.draft_id, s.rfc_message_id
             FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
             WHERE s.status = 'sending' AND d.account_email IS NOT NULL
             ORDER BY s.updated_at",
            [],
            |row| {
                Ok(read_key(row).ok().map(|key| Unanswered {
                    key,
                    rfc_message_id: row.get(2).ok(),
                }))
            },
        )?;

        Ok(unanswered.into_iter().flatten().collect())
    })
    .await
}

/// Records that the message is about to be handed to a server. Unless this answers `true`, it must
/// not be.
pub async fn mark_sending(
    db: &Db,
    key: &ScheduledKey,
    attempt_id: &str,
) -> Result<bool, StoreError> {
    let (key, attempt_id) = (key.clone(), attempt_id.to_owned());

    // Lost to a power cut, the message would be sent a second time after the restart.
    db.write_durably(Lane::Foreground, CHANGE, move |transaction, now| {
        let entered = enter(
            transaction,
            &key,
            &[Status::Preparing],
            Some(&attempt_id),
            State::sending(&attempt_id),
            now,
        )?;

        if entered {
            execute(
                transaction,
                "UPDATE scheduled_messages
                 SET attempt_count = attempt_count + 1, last_attempt_at = ?2
                 WHERE draft_id = ?1",
                params![key.draft_id.as_str(), now],
            )?;
        }

        Ok(entered)
    })
    .await
}

/// Gives up a claim before anything was sent. The message is due again after `delay_ms`.
pub async fn release(
    db: &Db,
    key: &ScheduledKey,
    attempt_id: &str,
    delay_ms: EpochMs,
) -> Result<bool, StoreError> {
    let (key, attempt_id) = (key.clone(), attempt_id.to_owned());

    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        enter(
            transaction,
            &key,
            &[Status::Preparing],
            Some(&attempt_id),
            State::scheduled(now + delay_ms),
            now,
        )
    })
    .await
}

/// Puts off a message that could not be made ready or that the server did not take. `since` is when
/// that first happened, and `attempts` counts this one.
pub async fn retry_later(
    db: &Db,
    key: &ScheduledKey,
    attempt_id: &str,
    attempts: u32,
    next_attempt_at: EpochMs,
    since: EpochMs,
) -> Result<bool, StoreError> {
    let (key, attempt_id) = (key.clone(), attempt_id.to_owned());

    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        let entered = enter(
            transaction,
            &key,
            &[Status::Preparing, Status::Sending],
            Some(&attempt_id),
            State::scheduled(next_attempt_at),
            now,
        )?;

        if entered {
            // An attempt that did not get to the server counts here, or it would be made every
            // minute for a day.
            execute(
                transaction,
                "UPDATE scheduled_messages
                 SET rate_limit_started_at = ?2, attempt_count = max(attempt_count, ?3)
                 WHERE draft_id = ?1",
                params![key.draft_id.as_str(), since, attempts],
            )?;
        }

        Ok(entered)
    })
    .await
}

/// Hands an attempt's message to the user.
pub async fn mark_attention(
    db: &Db,
    key: &ScheduledKey,
    attempt_id: &str,
    reason: AttentionReason,
) -> Result<bool, StoreError> {
    let (key, attempt_id) = (key.clone(), attempt_id.to_owned());

    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        enter(
            transaction,
            &key,
            &[Status::Preparing, Status::Sending],
            Some(&attempt_id),
            State::attention(reason),
            now,
        )
    })
    .await
}

pub async fn mark_sent(db: &Db, key: &ScheduledKey, attempt_id: &str) -> Result<bool, StoreError> {
    let (key, attempt_id) = (key.clone(), attempt_id.to_owned());

    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        enter(
            transaction,
            &key,
            &[Status::Sending],
            Some(&attempt_id),
            State::sent(),
            now,
        )
    })
    .await
}

/// Settles an unanswered message by whether it is in sent mail. If it is not, only the user can
/// say whether to send it again.
pub async fn settle_unanswered(
    db: &Db,
    key: &ScheduledKey,
    was_sent: bool,
) -> Result<bool, StoreError> {
    let key = key.clone();
    let state = if was_sent {
        State::sent()
    } else {
        State::attention(AttentionReason::OutcomeUnknown)
    };

    db.write(Lane::Foreground, CHANGE, move |transaction, now| {
        // The window that sent it was not told, and does not wait any more.
        reveal(transaction, &key)?;
        enter(transaction, &key, &[Status::Sending], None, state, now)
    })
    .await
}

/// Gives up the claims of an earlier run, which had sent nothing, and lists what was on its way when
/// it ended: no window waits for that any more. Before any claim of this one.
pub async fn release_all(db: &Db) -> Result<(), StoreError> {
    db.write(Lane::Foreground, CHANGE, |transaction, now| {
        execute(
            transaction,
            "UPDATE scheduled_messages
             SET status = 'scheduled', attempt_id = NULL, next_attempt_at = scheduled_at,
               revision = revision + 1, updated_at = ?1
             WHERE status = 'preparing'",
            [now],
        )?;
        execute(
            transaction,
            "UPDATE scheduled_messages SET is_on_its_way = false WHERE is_on_its_way",
            [],
        )
        .map(drop)
    })
    .await
}
