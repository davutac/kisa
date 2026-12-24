//! What a message says about who sent it.

use kisa_contracts::{AccountId, MessageId};
use kisa_db::{Db, StoreError};
use kisa_mail::store::MessageHeader;
use rusqlite::OptionalExtension;

use crate::sql::Json;

/// A message's kept headers; none when they or the message are not cached.
pub async fn read_message_headers(
    db: &Db,
    account_id: &AccountId,
    message_id: &MessageId,
) -> Result<Vec<MessageHeader>, StoreError> {
    let (account_id, message_id) = (account_id.clone(), message_id.clone());
    let headers = db
        .read("Could not load a sender", move |connection| {
            connection
                .prepare_cached(
                    "SELECT headers FROM mail_messages WHERE account_id = ?1 AND message_id = ?2",
                )?
                .query_row([account_id.as_str(), message_id.as_str()], |row| {
                    row.get::<_, Option<Json<Vec<MessageHeader>>>>(0)
                })
                .optional()
        })
        .await?;

    Ok(headers.flatten().map_or_else(Vec::new, |Json(kept)| kept))
}
