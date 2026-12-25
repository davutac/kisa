//! Scheduled mail as lists show it.

use std::num::NonZeroU32;

use kisa_contracts::{
    AccountId, AttentionReason, DeliveryState, DraftId, EpochMs, MAX_SCHEDULED_PREVIEW_LENGTH,
    SCHEDULED_PAGE_SIZE, ScheduledAttachment, ScheduledAttention, ScheduledKey, ScheduledPage,
    ScheduledPageRequest, ScheduledSummary, fallback,
};
use kisa_db::{Db, StoreError};
use kisa_shared::subject::truncate_subject;
use kisa_text::{utf16, whitespace};
use rusqlite::params;
use serde::Deserialize;

use super::delivery::read_key;
use super::{SCHEDULE_COLUMNS, Schedule, ScheduledError, Status, read_schedule};
use crate::sql::{Json, query_all, to_json};

/// What a list shows of the draft.
pub(super) struct Listed {
    /// Each one's name and media type.
    pub attachments: Vec<(String, String)>,
    pub body_text: String,
    pub is_reply: bool,
    pub recipients: Vec<String>,
    pub subject: String,
}

pub(super) fn summarize(
    key: ScheduledKey,
    listed: Listed,
    schedule: &Schedule,
) -> ScheduledSummary {
    let text = whitespace::collapse(&listed.body_text);

    ScheduledSummary {
        attachments: listed
            .attachments
            .into_iter()
            .map(|(filename, media_type)| ScheduledAttachment {
                filename,
                media_type,
            })
            .collect(),
        attention_reason: schedule.attention_reason,
        delivery_state: delivery_state(schedule),
        is_reply: listed.is_reply,
        key,
        next_attempt_at: schedule.next_attempt_at,
        preview: utf16::prefix(&text, MAX_SCHEDULED_PREVIEW_LENGTH).to_owned(),
        recipients: listed.recipients,
        revision: NonZeroU32::new(schedule.revision).unwrap_or(NonZeroU32::MIN),
        scheduled_at: schedule.scheduled_at,
        subject: truncate_subject(listed.subject.into()).into_owned(),
    }
}

fn delivery_state(schedule: &Schedule) -> DeliveryState {
    match schedule.status {
        Status::Attention => DeliveryState::Attention,
        Status::Preparing | Status::Sending => DeliveryState::Sending,
        Status::Scheduled | Status::Sent
            if schedule.attempt_count > 0 || schedule.rate_limit_started_at.is_some() =>
        {
            DeliveryState::Retrying
        }
        Status::Scheduled | Status::Sent => DeliveryState::Scheduled,
    }
}

/// Where a page ended: messages that need attention come first, then by when they are due.
struct Cursor {
    rank: u8,
    scheduled_at: EpochMs,
    draft_id: DraftId,
}

impl Cursor {
    fn parse(cursor: &str) -> Option<Self> {
        let mut parts = cursor.splitn(3, ':');

        Some(Self {
            rank: parts.next()?.parse().ok().filter(|rank| *rank <= 1)?,
            scheduled_at: parts.next()?.parse().ok()?,
            draft_id: DraftId::new(parts.next()?).ok()?,
        })
    }

    fn after(last: &ScheduledSummary) -> String {
        let rank = u8::from(last.delivery_state != DeliveryState::Attention);

        format!("{rank}:{}:{}", last.scheduled_at, last.key.draft_id)
    }
}

/// Only what a list shows of an attachment. One that cannot be read is left out.
#[derive(Deserialize)]
#[serde(untagged)]
enum ListedAttachment {
    #[serde(rename_all = "camelCase")]
    Known {
        filename: String,
        media_type: String,
    },
    Unknown(serde::de::IgnoredAny),
}

/// One page of the accounts' scheduled mail, without what has been sent.
pub async fn list_scheduled_page(
    db: &Db,
    request: &ScheduledPageRequest,
) -> Result<ScheduledPage, ScheduledError> {
    let cursor = match &request.cursor {
        Some(cursor) => Some(Cursor::parse(cursor).ok_or(ScheduledError::InvalidCursor)?),
        None => None,
    };
    let accounts = to_json(&request.account_ids);

    let read: Vec<Option<ScheduledSummary>> = db
        .read(fallback::LIST_SCHEDULED_MAIL_PAGE, move |connection| {
            query_all(
                connection,
                &format!(
                    // A reply has no subject of its own until it is written out for the server.
                    r#"SELECT d.account_email, s.draft_id, d.attachments, d.body_text,
                         iif(d.kind = 'new', d.subject, coalesce(
                           (SELECT m.subject FROM mail_messages m
                            WHERE m.account_id = d.account_email AND m.message_id = d.message_id),
                           d.subject)),
                         d."to", d.cc, d.bcc, d.kind <> 'new', {SCHEDULE_COLUMNS}
                       FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
                       WHERE d.account_email IN (SELECT value FROM json_each(?1))
                         AND s.status != 'sent' AND NOT s.is_on_its_way
                         AND (?2 IS NULL OR (s.status != 'attention', s.scheduled_at, s.draft_id)
                           > (?2, ?3, ?4))
                       ORDER BY s.status != 'attention', s.scheduled_at, s.draft_id
                       LIMIT {SCHEDULED_PAGE_SIZE} + 1"#
                ),
                params![
                    accounts,
                    cursor.as_ref().map(|cursor| cursor.rank),
                    cursor.as_ref().map(|cursor| cursor.scheduled_at),
                    cursor.as_ref().map(|cursor| cursor.draft_id.as_str()),
                ],
                read_summary,
            )
        })
        .await?;

    let has_more = read.len() > SCHEDULED_PAGE_SIZE;
    let mut items: Vec<_> = read.into_iter().flatten().collect();
    items.truncate(SCHEDULED_PAGE_SIZE);
    let next_cursor = items.last().filter(|_| has_more).map(Cursor::after);

    Ok(ScheduledPage { items, next_cursor })
}

/// What of a message can be read, so that it can at least be discarded, and hides no other. `None` for
/// one that cannot even be named.
fn read_summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<ScheduledSummary>> {
    let Ok(key) = read_key(row) else {
        return Ok(None);
    };
    let recipients = [5, 6, 7]
        .into_iter()
        .filter_map(|column| row.get(column).ok())
        .flat_map(|Json(addresses): Json<Vec<String>>| addresses)
        .collect();
    let attachments = row
        .get(2)
        .map(|Json(attachments): Json<Vec<ListedAttachment>>| attachments)
        .unwrap_or_default();
    let listed = Listed {
        attachments: attachments
            .into_iter()
            .filter_map(|attachment| match attachment {
                ListedAttachment::Known {
                    filename,
                    media_type,
                } => Some((filename, media_type)),
                ListedAttachment::Unknown(_) => None,
            })
            .collect(),
        body_text: row.get(3).unwrap_or_default(),
        is_reply: row.get(8).unwrap_or_default(),
        recipients,
        subject: row.get(4).unwrap_or_default(),
    };
    let schedule = read_schedule(row, 9).unwrap_or_else(|_| unreadable_schedule(row));

    Ok(Some(summarize(key, listed, &schedule)))
}

/// Where the message is in the list, which the next page goes on from, and that it needs the user.
fn unreadable_schedule(row: &rusqlite::Row<'_>) -> Schedule {
    let status: Option<Status> = row
        .get::<_, String>("status")
        .ok()
        .and_then(|status| Status::parse(&status));

    Schedule {
        attempt_count: 0,
        attention_reason: Some(AttentionReason::MessageInvalid),
        is_on_its_way: false,
        next_attempt_at: None,
        rate_limit_started_at: None,
        revision: 1,
        rfc_message_id: String::new(),
        scheduled_at: row.get("scheduled_at").unwrap_or_default(),
        status: status.unwrap_or(Status::Scheduled),
    }
}

/// Whether the accounts have scheduled mail, and how much of it waits for the user.
pub async fn read_attention(
    db: &Db,
    account_ids: &[AccountId],
) -> Result<ScheduledAttention, StoreError> {
    let accounts = to_json(account_ids);

    db.read(
        fallback::SCHEDULED_MAIL_ATTENTION_COUNT,
        move |connection| {
            connection
                .prepare_cached(
                    "SELECT count(*) FILTER (WHERE s.status = 'attention'), count(*) > 0
                     FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
                     WHERE d.account_email IN (SELECT value FROM json_each(?1))
                       AND s.status != 'sent' AND NOT s.is_on_its_way",
                )?
                .query_row([accounts], |row| {
                    Ok(ScheduledAttention {
                        count: row.get(0)?,
                        has_scheduled_mail: row.get(1)?,
                    })
                })
        },
    )
    .await
}
