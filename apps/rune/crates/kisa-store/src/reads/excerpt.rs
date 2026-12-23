//! A conversation's text and labels, for AI writing and categorizing. Nothing here marks mail read
//! or asks a server.

use std::collections::HashSet;

use kisa_contracts::{EpochMs, LabelId, ThreadKey, redacted_debug};
use kisa_db::{Db, StoreError};
use rusqlite::{OptionalExtension, params};

use crate::sql::{Count, Id, Json, query_all};

#[derive(Clone, PartialEq)]
pub struct ThreadExcerpt {
    pub subject: String,
    /// All of its messages, not only the ones here.
    pub message_count: u64,
    /// Newest first.
    pub messages: Vec<ThreadExcerptMessage>,
}

#[derive(Clone, PartialEq)]
pub struct ThreadExcerptMessage {
    /// `None` when it is not cached.
    pub body_text: Option<String>,
    pub from_address: String,
    pub received_at: EpochMs,
    pub subject: String,
    pub to: Vec<String>,
}

redacted_debug!(ThreadExcerpt { message_count });
redacted_debug!(ThreadExcerptMessage { received_at });

/// A conversation with its `newest` latest messages; `None` when it is not cached.
pub async fn read_thread_excerpt(
    db: &Db,
    key: &ThreadKey,
    newest: usize,
) -> Result<Option<ThreadExcerpt>, StoreError> {
    let key = key.clone();
    let newest = i64::try_from(newest).unwrap_or(i64::MAX);

    db.read("Could not load the conversation", move |connection| {
        let thread: Option<(String, Count)> = connection
            .prepare_cached(
                "SELECT subject, message_count FROM mail_threads
                 WHERE account_id = ?1 AND thread_id = ?2",
            )?
            .query_row([key.account_id.as_str(), key.thread_id.as_str()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let Some((subject, Count(message_count))) = thread else {
            return Ok(None);
        };

        let messages = query_all(
            connection,
            "SELECT body_text, from_address, received_at, subject, to_addresses
             FROM mail_messages
             WHERE account_id = ?1 AND thread_id = ?2
             ORDER BY received_at DESC, message_id DESC
             LIMIT ?3",
            params![key.account_id.as_str(), key.thread_id.as_str(), newest],
            |row| {
                let Json(to) = row.get(4)?;

                Ok(ThreadExcerptMessage {
                    body_text: row.get(0)?,
                    from_address: row.get(1)?,
                    received_at: row.get(2)?,
                    subject: row.get(3)?,
                    to,
                })
            },
        )?;

        Ok(Some(ThreadExcerpt {
            subject,
            message_count,
            messages,
        }))
    })
    .await
}

/// Every label on any message of a conversation.
pub async fn read_thread_label_ids(
    db: &Db,
    key: &ThreadKey,
) -> Result<HashSet<LabelId>, StoreError> {
    let key = key.clone();

    db.read(
        "Could not load the conversation's labels",
        move |connection| {
            let labels = query_all(
                connection,
                "SELECT DISTINCT label.value
             FROM mail_messages, json_each(mail_messages.label_ids) AS label
             WHERE mail_messages.account_id = ?1 AND mail_messages.thread_id = ?2",
                [key.account_id.as_str(), key.thread_id.as_str()],
                |row| row.get(0).map(|Id(label_id)| label_id),
            )?;

            Ok(labels.into_iter().collect())
        },
    )
    .await
}
