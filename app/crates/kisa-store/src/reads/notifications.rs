//! Which new messages deserve a notification, and what it may say.

use kisa_contracts::{AccountId, MessageId, ThreadId, redacted_debug};
use kisa_db::{Db, StoreError};
use kisa_text::body_code::{has_code_hint, has_six_digits};
use rusqlite::{Row, params};

use crate::sql::{Id, query_all, stored_code_state, to_json};

const MAX_CANDIDATES: usize = 25;
/// The largest message whose body is fetched just to word its notification.
const MAX_FETCH_BYTES: i64 = 128 * 1024;

/// An unread message that arrived in the Inbox.
#[derive(Clone, PartialEq, Eq)]
pub struct NotificationMessage {
    pub account_id: AccountId,
    pub from_address: String,
    pub from_name: Option<String>,
    /// This message's own code, not another's in the conversation: only it changes what a click
    /// on the notification does.
    pub has_one_time_code: bool,
    pub message_id: MessageId,
    /// Its body would tell whether it holds a code, and is small enough to fetch first.
    pub needs_body: bool,
    /// Empty when it could give a code away.
    pub snippet: String,
    /// Empty when it could give a code away.
    pub subject: String,
    pub thread_id: ThreadId,
}

redacted_debug!(NotificationMessage {
    account_id,
    thread_id,
    message_id,
    has_one_time_code,
    needs_body
});

/// The newest of `arrived` that are unread in the Inbox, at most five, and none for an account
/// with notifications turned off.
pub async fn read_notification_messages(
    db: &Db,
    account_id: &AccountId,
    arrived: &[MessageId],
) -> Result<Vec<NotificationMessage>, StoreError> {
    if arrived.is_empty() {
        return Ok(Vec::new());
    }

    let account_id = account_id.clone();
    let newest = to_json(&arrived[arrived.len().saturating_sub(MAX_CANDIDATES)..]);

    db.read(
        "Could not load new email notifications",
        move |connection| {
            // A conversation's row may name another message's code, so its presence hides the snippet
            // of every message in it.
            query_all(
                connection,
                concat!(
                    "SELECT mail_messages.account_id, mail_messages.message_id,
                        mail_messages.thread_id, mail_messages.from_address,
                        mail_messages.from_name, mail_messages.subject,
                        CASE WHEN mail_threads.otp_message_id IS NULL
                          THEN mail_messages.snippet ELSE '' END,
                        mail_messages.body_state, mail_messages.size, ",
                    stored_code_state!(),
                    " FROM mail_messages
                  JOIN mail_threads
                    ON mail_threads.account_id = mail_messages.account_id
                   AND mail_threads.thread_id = mail_messages.thread_id
                  LEFT JOIN account_settings
                    ON account_settings.account_email = mail_messages.account_id
                  WHERE mail_messages.account_id = ?1
                    AND mail_messages.message_id IN (SELECT value FROM json_each(?2))
                    AND coalesce(account_settings.notifications_enabled, 1) = 1
                    AND mail_messages.is_unread = 1
                    AND EXISTS (
                      SELECT 1 FROM json_each(mail_messages.label_ids) WHERE value = 'INBOX'
                    )
                  ORDER BY mail_messages.received_at DESC, mail_messages.message_id DESC
                  LIMIT 5"
                ),
                params![account_id.as_str(), newest],
                read_message,
            )
        },
    )
    .await
}

fn read_message(row: &Row<'_>) -> rusqlite::Result<NotificationMessage> {
    let Id(account_id) = row.get(0)?;
    let Id(message_id) = row.get(1)?;
    let Id(thread_id) = row.get(2)?;
    let subject: String = row.get(5)?;
    let snippet: String = row.get(6)?;
    let body_state: String = row.get(7)?;
    let size: i64 = row.get(8)?;
    let has_code: Option<bool> = row.get(9)?;

    // A message can look like a sign-in alert even when two numbers, or an incomplete body, make
    // it unsafe to choose one for the clipboard.
    let has_digits = has_six_digits(&subject) || has_six_digits(&snippet);
    let hides_all = has_code == Some(true) || (has_digits && has_code_hint(&subject, &snippet));
    let shows_snippet = has_code == Some(false) && !hides_all;
    let shows_subject = !hides_all && (body_state == "ready" || !has_six_digits(&subject));

    Ok(NotificationMessage {
        account_id,
        from_address: row.get(3)?,
        from_name: row.get(4)?,
        has_one_time_code: has_code == Some(true),
        message_id,
        needs_body: has_code.is_none() && body_state == "none" && size <= MAX_FETCH_BYTES,
        snippet: if shows_snippet {
            snippet
        } else {
            String::new()
        },
        subject: if shows_subject {
            subject
        } else {
            String::new()
        },
        thread_id,
    })
}
