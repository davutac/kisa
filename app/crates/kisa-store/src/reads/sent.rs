//! What the user sent, for learning how they write.

use kisa_contracts::{AccountId, redacted_debug};
use kisa_db::{Db, StoreError};
use rusqlite::{Connection, params};

use crate::message_content::read_stored_html;
use crate::sql::{Json, query_all};

/// The conversations of an account that are looked through, newest first, so that the time this takes
/// does not grow with the mailbox.
const MAX_THREADS: i64 = 1_000;

/// The account's sent messages with a cached body. Drafts carry the label too, and mail in Trash or
/// Spam is mail the user does not want used. A conversation counts as being there only once all of it
/// is, so each message is asked too.
const SENT: &str = "FROM (
       SELECT account_id, thread_id, latest_at FROM mail_threads
       WHERE is_in_sent = 1 AND account_id = ?1 AND is_in_trash = 0 AND is_in_spam = 0
       ORDER BY latest_at DESC LIMIT ?2
     ) AS thread
     JOIN mail_messages AS message USING (account_id, thread_id)
     WHERE message.label_ids LIKE '%\"SENT\"%' AND NOT message.is_draft
       AND message.label_ids NOT LIKE '%\"TRASH\"%' AND message.label_ids NOT LIKE '%\"SPAM\"%'
       AND message.body_state = 'ready'";

#[derive(Clone, PartialEq, Eq)]
pub struct SentMessage {
    pub account_id: AccountId,
    pub body_html: Option<String>,
    pub body_text: Option<String>,
    pub subject: String,
    pub to: Vec<String>,
}

redacted_debug!(SentMessage { account_id });

/// The `newest` messages that the account sent, latest first.
pub async fn read_sent_messages(
    db: &Db,
    account_id: &AccountId,
    newest: usize,
) -> Result<Vec<SentMessage>, StoreError> {
    let account_id = account_id.clone();
    let newest = i64::try_from(newest).unwrap_or(i64::MAX);

    db.read("Could not load sent emails", move |connection| {
        query_all(
            connection,
            &format!(
                "SELECT message.body_html, message.body_text, message.subject, message.to_addresses
                 {SENT} ORDER BY message.received_at DESC, message.message_id DESC LIMIT ?3"
            ),
            params![account_id.as_str(), MAX_THREADS, newest],
            |row| {
                let Json(to) = row.get(3)?;

                Ok(SentMessage {
                    account_id: account_id.clone(),
                    body_html: row
                        .get_ref(0)?
                        .as_blob_or_null()?
                        .and_then(read_stored_html),
                    body_text: row.get(1)?,
                    subject: row.get(2)?,
                    to,
                })
            },
        )
    })
    .await
}

/// How many messages each connected account sent, counted up to `most`.
pub async fn count_sent_messages(
    db: &Db,
    most: usize,
) -> Result<Vec<(AccountId, usize)>, StoreError> {
    let most = i64::try_from(most).unwrap_or(i64::MAX);

    db.read("Could not look for sent emails", move |connection| {
        accounts(connection)?
            .into_iter()
            .map(|account_id| {
                let count: i64 = connection
                    .prepare_cached(&format!("SELECT count(*) FROM (SELECT 1 {SENT} LIMIT ?3)"))?
                    .query_row(params![account_id.as_str(), MAX_THREADS, most], |row| {
                        row.get(0)
                    })?;
                Ok((account_id, usize::try_from(count).unwrap_or_default()))
            })
            .collect()
    })
    .await
}

fn accounts(connection: &Connection) -> rusqlite::Result<Vec<AccountId>> {
    query_all(
        connection,
        "SELECT account_id FROM mail_accounts ORDER BY sort_order, account_id",
        [],
        |row| row.get(0).map(|crate::sql::Id(account_id)| account_id),
    )
}
