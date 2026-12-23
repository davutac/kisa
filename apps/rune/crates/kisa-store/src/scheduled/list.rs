//! Scheduled mail as lists show it.

use std::num::NonZeroU32;

use kisa_contracts::{
    AccountId, DeliveryState, DraftId, EpochMs, MAX_SCHEDULED_PREVIEW_LENGTH, SCHEDULED_PAGE_SIZE,
    ScheduledAttachment, ScheduledAttention, ScheduledKey, ScheduledPage, ScheduledPageRequest,
    ScheduledSummary, fallback,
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

    let mut items = db
        .read(fallback::LIST_SCHEDULED_MAIL_PAGE, move |connection| {
            query_all(
                connection,
                &format!(
                    r#"SELECT d.account_email, s.draft_id, d.attachments, d.body_text, d.subject,
                         d."to", d.cc, d.bcc, {SCHEDULE_COLUMNS}
                       FROM scheduled_messages s JOIN mail_drafts d ON d.id = s.draft_id
                       WHERE d.account_email IN (SELECT value FROM json_each(?1))
                         AND s.status != 'sent'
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

    let has_more = items.len() > SCHEDULED_PAGE_SIZE;
    items.truncate(SCHEDULED_PAGE_SIZE);
    let next_cursor = items.last().filter(|_| has_more).map(Cursor::after);

    Ok(ScheduledPage { items, next_cursor })
}

fn read_summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledSummary> {
    let Json(attachments): Json<Vec<ListedAttachment>> = row.get(2)?;
    let Json(mut recipients): Json<Vec<String>> = row.get(5)?;

    for column in [6, 7] {
        let Json(more): Json<Vec<String>> = row.get(column)?;
        recipients.extend(more);
    }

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
        body_text: row.get(3)?,
        recipients,
        subject: row.get(4)?,
    };

    Ok(summarize(read_key(row)?, listed, &read_schedule(row, 8)?))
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
                       AND s.status != 'sent'",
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
