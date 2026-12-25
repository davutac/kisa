//! Messages to be sent later: a saved draft, and beside it where its delivery has got to.
//!
//! ```text
//! scheduled -> preparing -> sending -> sent (deleted once the user has been told)
//!     ^            |           |
//!     |            v           v
//!     +------- attention <-----+
//! ```
//!
//! `sending` is committed before a message is handed to a server and left only for an answer, or
//! for what a look in sent mail finds. A message in that state is never sent again on its own, so
//! a crash cannot send it twice.
//!
//! The user can change a message only while it is `scheduled` or needs attention. An open editor
//! does not hold it back: the stored message goes out when it is due, and the editor's next
//! action is refused.
//!
//! A message the user sends now takes the same way, due once its Undo delay has passed, so that it
//! survives a quit or a crash at any moment. While the window that sent it waits for the answer it is
//! *on its way*: in no list, and told of by that window alone. See [`sends`].
//!
//! Every change here is one transaction on the one thread that writes, so of two that race the
//! second finds what the first left. [`delivery`] is the worker's side, [`outcomes`] what the user
//! has still to be told, and the rest is what the user asks for.

pub mod delivery;
mod list;
pub mod outcomes;
pub mod sends;
mod user;

use kisa_contracts::{
    AttentionReason, DraftKind, EpochMs, ScheduledKey, ScheduledSummary, ThreadId,
};
use kisa_db::StoreError;
use rusqlite::types::FromSqlError;
use rusqlite::{OptionalExtension, Row, Transaction, params};
use uuid::Uuid;

use crate::drafts::{DRAFT_COLUMNS, StoredDraft, read_draft};
use crate::sql::{Id, execute, to_json};

pub use list::{list_scheduled_page, read_attention};
pub use user::{
    Discarded, EditOutcome, EditedMessage, NewSchedule, Restart, Scheduled, cancel_to_stash,
    discard_scheduled, finish_edit, forget_account_scheduled, load_scheduled, schedule, send_now,
};

/// Why a scheduled message was not changed, displayed as the sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScheduledError {
    #[error("The account is no longer connected")]
    AccountGone,
    #[error("This email is already scheduled")]
    AlreadyScheduled,
    #[error("This draft belongs to another account")]
    AnotherAccount,
    #[error("The scheduled email is already being sent")]
    BeingSent,
    /// Also one that has been sent, whose row only waits for the user to be told.
    #[error("The scheduled email no longer exists")]
    Gone,
    #[error("The scheduled email page cursor is invalid")]
    InvalidCursor,
    /// A conversation keeps one draft, and by now it has another.
    #[error("The conversation has a newer reply. Send or discard that one first.")]
    NewerReply,
    /// Replies are written in their conversation.
    #[error("Cancel this reply to change it. It goes back to its conversation.")]
    IsReply,
    #[error(
        "The mail server may already have sent this email. Confirm the possible duplicate before sending it again."
    )]
    PossibleDuplicate,
    #[error("{}", .0.what)]
    Store(#[from] StoreError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Attention,
    Preparing,
    Scheduled,
    Sending,
    Sent,
}

impl Status {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Attention => "attention",
            Self::Preparing => "preparing",
            Self::Scheduled => "scheduled",
            Self::Sending => "sending",
            Self::Sent => "sent",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [
            Self::Attention,
            Self::Preparing,
            Self::Scheduled,
            Self::Sending,
            Self::Sent,
        ]
        .into_iter()
        .find(|status| status.as_str() == value)
    }
}

/// The columns that say which state a message is in. The table's checks tie them together.
#[derive(Clone, Copy)]
struct State<'a> {
    status: Status,
    attempt_id: Option<&'a str>,
    attention_reason: Option<AttentionReason>,
    next_attempt_at: Option<EpochMs>,
}

impl<'a> State<'a> {
    const fn of(status: Status) -> Self {
        Self {
            status,
            attempt_id: None,
            attention_reason: None,
            next_attempt_at: None,
        }
    }

    const fn attention(reason: AttentionReason) -> Self {
        Self {
            attention_reason: Some(reason),
            ..Self::of(Status::Attention)
        }
    }

    const fn preparing(attempt_id: &'a str) -> Self {
        Self {
            attempt_id: Some(attempt_id),
            ..Self::of(Status::Preparing)
        }
    }

    const fn scheduled(next_attempt_at: EpochMs) -> Self {
        Self {
            next_attempt_at: Some(next_attempt_at),
            ..Self::of(Status::Scheduled)
        }
    }

    const fn sending(attempt_id: &'a str) -> Self {
        Self {
            attempt_id: Some(attempt_id),
            ..Self::of(Status::Sending)
        }
    }

    const fn sent() -> Self {
        Self::of(Status::Sent)
    }
}

/// Moves a message on if it is in one of the `from` states, and in that attempt where one is
/// given. A new outcome is one the user has not been told of.
fn enter(
    transaction: &Transaction<'_>,
    key: &ScheduledKey,
    from: &[Status],
    attempt_id: Option<&str>,
    state: State<'_>,
    now: EpochMs,
) -> rusqlite::Result<bool> {
    let from: Vec<&str> = from.iter().map(|status| status.as_str()).collect();

    execute(
        transaction,
        "UPDATE scheduled_messages SET
           status = ?1, attempt_id = ?2, attention_reason = ?3, next_attempt_at = ?4,
           notification_claim_id = NULL, notification_claimed_at = NULL, notified_at = NULL,
           revision = revision + 1, updated_at = ?5
         WHERE draft_id = ?6
           AND status IN (SELECT value FROM json_each(?7))
           AND (?8 IS NULL OR attempt_id = ?8)
           AND EXISTS (SELECT 1 FROM mail_drafts d WHERE d.id = ?6 AND d.account_email = ?9)",
        params![
            state.status.as_str(),
            state.attempt_id,
            state.attention_reason.map(AttentionReason::as_str),
            state.next_attempt_at,
            now,
            key.draft_id.as_str(),
            to_json(&from),
            attempt_id,
            key.account_id.as_str(),
        ],
    )
    .map(|changed| changed == 1)
}

/// How far a message has got.
#[derive(Clone, Debug)]
struct Schedule {
    attempt_count: u32,
    attention_reason: Option<AttentionReason>,
    is_on_its_way: bool,
    next_attempt_at: Option<EpochMs>,
    rate_limit_started_at: Option<EpochMs>,
    revision: u32,
    rfc_message_id: String,
    scheduled_at: EpochMs,
    status: Status,
}

impl Schedule {
    fn may_have_been_sent(&self) -> bool {
        self.attention_reason == Some(AttentionReason::OutcomeUnknown)
    }
}

/// The columns [`read_schedule`] takes, of `scheduled_messages` aliased `s`.
const SCHEDULE_COLUMNS: &str = "s.attempt_count, s.attention_reason, s.next_attempt_at,
    s.rate_limit_started_at, s.revision, s.rfc_message_id, s.scheduled_at, s.status,
    s.is_on_its_way";

/// Reads [`SCHEDULE_COLUMNS`] from column `first` on.
fn read_schedule(row: &Row<'_>, first: usize) -> rusqlite::Result<Schedule> {
    let attention_reason: Option<String> = row.get(first + 1)?;

    Ok(Schedule {
        attempt_count: row.get(first)?,
        attention_reason: attention_reason
            .map(|reason| AttentionReason::parse(&reason).ok_or(FromSqlError::InvalidType))
            .transpose()?,
        next_attempt_at: row.get(first + 2)?,
        rate_limit_started_at: row.get(first + 3)?,
        revision: row.get(first + 4)?,
        rfc_message_id: row.get(first + 5)?,
        scheduled_at: row.get(first + 6)?,
        status: Status::parse(row.get_ref(first + 7)?.as_str()?)
            .ok_or(FromSqlError::InvalidType)?,
        is_on_its_way: row.get(first + 8)?,
    })
}

/// How many columns [`SCHEDULE_COLUMNS`] has.
const SCHEDULE_COLUMN_COUNT: usize = 9;

/// Columns of [`DRAFT_COLUMNS`].
const DRAFT_COLUMN_COUNT: usize = 16;

struct Stored {
    /// With its conversation, if it is a reply.
    draft: StoredDraft,
    schedule: Schedule,
}

fn load(connection: &rusqlite::Connection, key: &ScheduledKey) -> rusqlite::Result<Option<Stored>> {
    connection
        .prepare_cached(&format!(
            "SELECT {DRAFT_COLUMNS}, {SCHEDULE_COLUMNS}, s.reply_thread_id
             FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
             WHERE s.draft_id = ?1 AND d.account_email = ?2"
        ))?
        .query_row(
            params![key.draft_id.as_str(), key.account_id.as_str()],
            |row| {
                let mut draft = read_draft(row)?;
                let reply_to: Option<Id<ThreadId>> =
                    row.get(DRAFT_COLUMN_COUNT + SCHEDULE_COLUMN_COUNT)?;

                if let Some(Id(thread_id)) = reply_to {
                    draft.thread_id = Some(thread_id);
                }

                Ok(Stored {
                    draft,
                    schedule: read_schedule(row, DRAFT_COLUMN_COUNT)?,
                })
            },
        )
        .optional()
}

impl Stored {
    fn is_reply(&self) -> bool {
        self.draft.kind != DraftKind::New
    }

    fn summary(&self, key: &ScheduledKey) -> ScheduledSummary {
        list::summarize(
            key.clone(),
            list::Listed {
                attachments: self
                    .draft
                    .attachments
                    .iter()
                    .flatten()
                    .map(|attachment| (attachment.filename.clone(), attachment.media_type.clone()))
                    .collect(),
                body_text: self.draft.body.text.clone(),
                is_reply: self.is_reply(),
                recipients: [&self.draft.to, &self.draft.cc, &self.draft.bcc]
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect(),
                subject: self.draft.subject.clone(),
            },
            &self.schedule,
        )
    }
}

/// The Message-ID a message keeps through every attempt, by which it is found in sent mail.
fn new_rfc_message_id() -> String {
    format!("<{}@scheduled.kisa.invalid>", Uuid::new_v4())
}
