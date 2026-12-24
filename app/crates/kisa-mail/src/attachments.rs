//! Fetching one attachment when the user opens it.

use kisa_contracts::redacted_debug;

use crate::errors::MailError;
use crate::ids::MessageId;
use crate::sync::SyncScope;
use crate::text_decoding::decode_transfer_encoding;

/// The largest attachment Kisa downloads; Gmail caps a message near 35 MB.
pub const MAX_ATTACHMENT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct FetchedAttachment {
    pub bytes: Vec<u8>,
    pub filename: String,
    pub media_type: String,
}

redacted_debug!(FetchedAttachment { media_type });

/// Downloads one attachment by its part number, only when the user opens or saves it, and removes
/// its transfer encoding. `None` when the message or part is gone from the server.
pub async fn fetch_attachment(
    scope: &mut SyncScope<'_>,
    message_id: &MessageId,
    section: &str,
) -> Result<Option<FetchedAttachment>, MailError> {
    let stored = scope
        .store
        .find_attachment(&scope.account_id, message_id, section)
        .await?;

    let Some(attachment) = stored else {
        return Ok(None);
    };

    let fetched = scope
        .session
        .fetch_section(
            &attachment.mailbox_path,
            attachment.uid_validity,
            attachment.uid,
            &attachment.section,
            MAX_ATTACHMENT_BYTES,
        )
        .await?;

    let Some(bytes) = fetched else {
        return Ok(None);
    };

    if bytes.len() as u64 >= MAX_ATTACHMENT_BYTES {
        return Err(scope.refusal("The attachment is too large to open in Kisa"));
    }

    Ok(Some(FetchedAttachment {
        bytes: decode_transfer_encoding(&bytes, attachment.encoding.as_deref()).into_owned(),
        filename: attachment.filename,
        media_type: attachment.media_type,
    }))
}
