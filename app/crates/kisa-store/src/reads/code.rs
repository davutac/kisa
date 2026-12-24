//! The one-time code of a conversation.

use kisa_contracts::{ThreadKey, fallback};
use kisa_db::{Db, StoreError};
use kisa_mail::store::MessageHeader;
use kisa_text::body_code::{MAX_CODE_TEXT, read_body_code};
use kisa_text::one_time_code::OneTimeCode;
use kisa_text::otp::read_otp_token;
use rusqlite::{OptionalExtension, params};

use crate::sql::Json;

/// The code in the message the conversation's row names now, which may be newer than the row the
/// user clicked. Nothing stores the code by itself, so it is read out of the message again.
pub async fn read_thread_code(db: &Db, key: &ThreadKey) -> Result<Option<OneTimeCode>, StoreError> {
    let key = key.clone();
    let stored = db
        .read(fallback::COPY_ONE_TIME_CODE, move |connection| {
            connection
                .prepare_cached(
                    "SELECT m.headers, c.offset,
                            CASE WHEN c.offset IS NOT NULL THEN substr(m.body_text, 1, ?3) END
                     FROM mail_threads t
                     JOIN mail_messages m
                       ON m.account_id = t.account_id
                      AND m.thread_id = t.thread_id
                      AND m.message_id = t.otp_message_id
                     LEFT JOIN mail_body_codes c
                       ON c.account_id = m.account_id AND c.message_id = m.message_id
                     WHERE t.account_id = ?1 AND t.thread_id = ?2",
                )?
                .query_row(
                    params![
                        key.account_id.as_str(),
                        key.thread_id.as_str(),
                        MAX_CODE_TEXT as i64
                    ],
                    |row| {
                        let headers: Option<Json<Vec<MessageHeader>>> = row.get(0)?;
                        let offset: Option<i64> = row.get(1)?;
                        let text: Option<String> = row.get(2)?;

                        Ok((headers, offset, text))
                    },
                )
                .optional()
        })
        .await?;

    let Some((headers, offset, text)) = stored else {
        return Ok(None);
    };
    let headers = headers.map_or_else(Vec::new, |Json(headers)| headers);
    let named = read_otp_token(headers.iter().map(|header| (&*header.name, &*header.value)));

    Ok(named.or_else(|| read_body_code(&text?, usize::try_from(offset?).ok()?)))
}
