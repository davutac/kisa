//! A conversation as a list row.

use kisa_contracts::{AccountId, LabelId, ThreadId, ThreadSummary};
use kisa_db::{Db, StoreError};
use kisa_mail::ids::{SystemLabel, user_label_path};
use kisa_mail::listing::ConversationPlaces;
use kisa_shared::places::{ListingFacts, listing_places};
use rusqlite::{Row, params};

use super::attachments::to_attachment_summary;
use crate::projections::ThreadAttachment;
use crate::sql::{Count, ID_CHUNK_SIZE, Id, Json, query_all, to_json};

/// The columns [`read_summary`] takes, of `mail_threads` aliased `t`.
macro_rules! summary_columns {
    () => {
        "t.account_id, t.thread_id, t.attachments, t.from_name, t.from_address, t.has_attachments,
         t.otp_message_id IS NOT NULL, t.is_unread, t.label_ids, t.latest_at, t.message_count,
         t.is_in_inbox, t.is_in_sent, t.is_in_spam, t.is_in_trash, t.snippet, t.subject"
    };
}

pub(crate) const SUMMARY_COLUMNS: &str = summary_columns!();

pub(crate) fn read_summary(row: &Row<'_>) -> rusqlite::Result<ThreadSummary> {
    let Id(account_id) = row.get(0)?;
    let Id(thread_id) = row.get(1)?;
    let Json(attachments): Json<Vec<ThreadAttachment>> = row.get(2)?;
    let from_name: Option<String> = row.get(3)?;
    let from_address: String = row.get(4)?;
    let Json(label_ids): Json<Vec<LabelId>> = row.get(8)?;
    let Count(message_count) = row.get(10)?;
    let places = ConversationPlaces {
        is_in_inbox: row.get(11)?,
        is_in_sent: row.get(12)?,
        is_in_spam: row.get(13)?,
        is_in_trash: row.get(14)?,
    };

    Ok(ThreadSummary {
        account_id,
        attachments: attachments
            .iter()
            .map(|listed| to_attachment_summary(&listed.attachment, &listed.message_id))
            .collect(),
        from: format_mailbox(from_name.as_deref(), &from_address),
        has_attachments: row.get(5)?,
        has_one_time_code: row.get(6)?,
        is_unread: row.get(7)?,
        labels: label_ids.iter().map(label_name).collect(),
        latest_at: row.get(9)?,
        message_count: u32::try_from(message_count).unwrap_or(u32::MAX),
        places: places_of(places, &label_ids),
        snippet: row.get(15)?,
        subject: row.get(16)?,
        thread_id,
    })
}

/// The rows of these conversations, in no particular order. One without a row is left out.
pub async fn read_thread_summaries(
    db: &Db,
    account_id: &AccountId,
    thread_ids: &[ThreadId],
) -> Result<Vec<ThreadSummary>, StoreError> {
    if thread_ids.is_empty() {
        return Ok(Vec::new());
    }

    let account_id = account_id.clone();
    let chunks: Vec<String> = thread_ids.chunks(ID_CHUNK_SIZE).map(to_json).collect();

    db.read("Could not load updated mail", move |connection| {
        let mut summaries = Vec::new();

        for chunk in &chunks {
            summaries.extend(query_all(
                connection,
                concat!(
                    "SELECT ",
                    summary_columns!(),
                    " FROM mail_threads t
                     WHERE t.account_id = ?1
                       AND t.thread_id IN (SELECT value FROM json_each(?2))"
                ),
                params![account_id.as_str(), chunk],
                read_summary,
            )?);
        }

        Ok(summaries)
    })
    .await
}

/// The places that list a conversation filed and labelled so.
pub(super) fn places_of(filed: ConversationPlaces, label_ids: &[LabelId]) -> Vec<String> {
    let user_labels: Vec<String> = label_ids
        .iter()
        .filter_map(|label_id| user_label_path(label_id.as_str()))
        .map(str::to_owned)
        .collect();

    listing_places(&ListingFacts {
        is_in_inbox: filed.is_in_inbox,
        is_in_sent: filed.is_in_sent,
        is_in_spam: filed.is_in_spam,
        is_in_trash: filed.is_in_trash,
        is_starred: label_ids
            .iter()
            .any(|label_id| *label_id == SystemLabel::Starred),
        user_labels: &user_labels,
    })
}

/// What the UI calls a label: a user label by its path, a system label by its id.
pub fn label_name(label_id: &LabelId) -> String {
    user_label_path(label_id.as_str())
        .unwrap_or(label_id.as_str())
        .to_owned()
}

/// `Name <address>`, quoting a name the address grammar would misread.
pub fn format_mailbox(name: Option<&str>, address: &str) -> String {
    if address.is_empty() {
        return name.unwrap_or("Unknown sender").to_owned();
    }

    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return address.to_owned();
    };

    if name.contains(['"', ',', ':', ';', '<', '>', '@']) {
        format!("\"{}\" <{address}>", name.replace(['"', '\\'], ""))
    } else {
        format!("{name} <{address}>")
    }
}
