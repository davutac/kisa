//! The signature a message is sent with.

use kisa_contracts::{AccountId, HtmlAndText, SignatureSnapshot};
use kisa_db::rusqlite::{OptionalExtension, params};
use kisa_db::{Db, StoreError};
use kisa_shared::signature::stitch_signature;

use crate::outgoing_message::OutgoingAttachment;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SignatureError {
    #[error("The signature does not match its account")]
    AnotherAccount,
    #[error("{}", .0.what)]
    Store(#[from] StoreError),
}

/// Puts the signature below the body, and its image among the attachments.
pub(crate) async fn sign(
    db: &Db,
    account_id: &AccountId,
    body: HtmlAndText,
    signature: Option<&SignatureSnapshot>,
    attachments: &mut Vec<OutgoingAttachment>,
) -> Result<HtmlAndText, SignatureError> {
    let Some(signature) = signature else {
        return Ok(body);
    };

    if signature.account_id != *account_id {
        return Err(SignatureError::AnotherAccount);
    }

    if let Some((asset_id, content_id)) = signature.image() {
        let key = (account_id.clone(), asset_id.clone());
        let content_id = content_id.to_string();
        let image = db
            .read("Could not load the signature image", move |connection| {
                connection
                    .prepare_cached(
                        "SELECT rendered_data, filename, media_type FROM signature_images
                         WHERE account_email = ?1 AND id = ?2",
                    )?
                    .query_row(params![key.0.as_str(), key.1.as_str()], |row| {
                        Ok(OutgoingAttachment {
                            bytes: row.get::<_, Vec<u8>>(0)?.into(),
                            content_id: Some(content_id),
                            filename: row.get(1)?,
                            media_type: row.get(2)?,
                        })
                    })
                    .optional()
            })
            .await?;
        attachments.extend(image);
    }

    Ok(stitch_signature(body, Some(signature)))
}
