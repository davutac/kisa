//! Attachments as the UI shows them.

use kisa_contracts::{AccountId, AttachmentId, AttachmentSummary, MessageId};
use kisa_db::{Db, StoreError};
use kisa_text::filename::sanitize_attachment_filename;
use rusqlite::OptionalExtension;

use crate::message_content::StoredMailAttachment;
use crate::sql::Json;

/// The sender wrote the file name, so it is cleaned here, before anything shows it.
pub fn to_attachment_summary(
    attachment: &StoredMailAttachment,
    message_id: &MessageId,
) -> AttachmentSummary {
    let filename = if attachment.filename.is_empty() {
        fallback_filename(&attachment.media_type)
    } else {
        attachment.filename.clone()
    };

    AttachmentSummary {
        attachment_id: AttachmentId::new(&*attachment.section).ok(),
        filename: sanitize_attachment_filename(&filename),
        media_type: attachment.media_type.clone(),
        message_id: message_id.clone(),
        part_id: Some(attachment.section.clone()),
        size: attachment.size,
    }
}

/// `attachment.pdf` for an unnamed `application/pdf`.
fn fallback_filename(media_type: &str) -> String {
    let extension: String = media_type
        .split('/')
        .nth(1)
        .unwrap_or("bin")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();

    if extension.is_empty() {
        "attachment.bin".to_owned()
    } else {
        format!("attachment.{extension}")
    }
}

/// The attachment a message holds in this part, if it is cached.
pub async fn read_attachment(
    db: &Db,
    account_id: &AccountId,
    message_id: &MessageId,
    section: &str,
) -> Result<Option<AttachmentSummary>, StoreError> {
    let (account_id, message) = (account_id.clone(), message_id.clone());
    let attachments = db
        .read("Could not find attachment", move |connection| {
            connection
                .prepare_cached(
                    "SELECT attachments FROM mail_messages
                     WHERE account_id = ?1 AND message_id = ?2",
                )?
                .query_row([account_id.as_str(), message.as_str()], |row| {
                    row.get::<_, Option<Json<Vec<StoredMailAttachment>>>>(0)
                })
                .optional()
        })
        .await?
        .flatten();

    Ok(attachments.and_then(|Json(attachments)| {
        attachments
            .iter()
            .find(|attachment| attachment.section == section)
            .map(|attachment| to_attachment_summary(attachment, message_id))
    }))
}
