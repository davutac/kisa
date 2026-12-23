//! A whole conversation.

use std::collections::HashSet;

use kisa_contracts::{
    EpochMs, LabelId, MailThread, MessageBody, MessageId, ThreadKey, ThreadMessage, fallback,
    redacted_debug,
};
use kisa_db::{Db, StoreError};
use kisa_mail::ids::SystemLabel;
use kisa_mail::listing::{ConversationPlaces, Labelled, listed_messages};
use kisa_mail::store::MessageHeader;
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::attachments::to_attachment_summary;
use super::summary::{format_mailbox, label_name, places_of};
use crate::message_content::{StoredMailAttachment, read_stored_html};
use crate::sql::{Id, Json, query_all};

const NO_SUBJECT: &str = "(No subject)";

/// A cached conversation, and what opening it needs besides what is shown.
#[derive(Clone, Debug)]
pub struct Conversation {
    /// `awaits_server` says only that the conversation is unread. The engine adds the inline images
    /// it finds missing, and the senders' logos.
    pub thread: MailThread,
    /// One for each of the thread's messages, in the same order.
    pub sources: Vec<MessageSource>,
    pub is_unread: bool,
    /// Some message's body is not cached.
    pub missing_bodies: bool,
}

/// What inline images, sender logos and replies take from a message.
#[derive(Clone)]
pub struct MessageSource {
    /// Every part, the unnamed inline images included.
    pub attachments: Vec<StoredMailAttachment>,
    pub from_address: String,
    pub headers: Vec<MessageHeader>,
}

redacted_debug!(MessageSource {
    attachments,
    headers
});

/// A cached conversation, oldest message first; `None` when it is not in the cache.
pub async fn read_conversation(
    db: &Db,
    key: &ThreadKey,
) -> Result<Option<Conversation>, StoreError> {
    let key = key.clone();

    db.read(fallback::LOAD_THREAD, move |connection| {
        conversation(connection, key)
    })
    .await
}

struct Filing {
    is_unread: bool,
    label_ids: Vec<LabelId>,
    places: ConversationPlaces,
}

struct CachedMessage {
    has_body: bool,
    label_ids: Vec<LabelId>,
    message: ThreadMessage,
    source: MessageSource,
}

impl Labelled for CachedMessage {
    fn label_ids(&self) -> &[LabelId] {
        &self.label_ids
    }
}

fn conversation(connection: &Connection, key: ThreadKey) -> rusqlite::Result<Option<Conversation>> {
    let Some(filing) = filing(connection, &key)? else {
        return Ok(None);
    };

    let mut cached = messages(connection, &key)?;
    // The messages the list's row was built from, so that opening a conversation shows what its
    // row promised.
    let listed: HashSet<MessageId> = listed_messages(&cached)
        .into_iter()
        .map(|cached| cached.message.id.clone())
        .collect();
    cached.retain(|cached| listed.contains(&cached.message.id));
    let missing_bodies = cached.iter().any(|cached| !cached.has_body);
    let (messages, sources): (Vec<_>, Vec<_>) = cached
        .into_iter()
        .map(|cached| (cached.message, cached.source))
        .unzip();

    Ok(Some(Conversation {
        is_unread: filing.is_unread,
        missing_bodies,
        sources,
        thread: MailThread {
            account_id: key.account_id,
            awaits_server: filing.is_unread,
            labels: filing
                .label_ids
                .iter()
                .filter(|label_id| **label_id != SystemLabel::Unread)
                .map(label_name)
                .collect(),
            places: places_of(filing.places, &filing.label_ids),
            subject: messages.first().map_or_else(
                || NO_SUBJECT.to_owned(),
                |message: &ThreadMessage| message.subject.clone(),
            ),
            messages,
            thread_id: key.thread_id,
        },
    }))
}

fn filing(connection: &Connection, key: &ThreadKey) -> rusqlite::Result<Option<Filing>> {
    connection
        .prepare_cached(
            "SELECT is_unread, label_ids, is_in_inbox, is_in_sent, is_in_spam, is_in_trash
             FROM mail_threads WHERE account_id = ?1 AND thread_id = ?2",
        )?
        .query_row(
            params![key.account_id.as_str(), key.thread_id.as_str()],
            |row| {
                let Json(label_ids) = row.get(1)?;

                Ok(Filing {
                    is_unread: row.get(0)?,
                    label_ids,
                    places: ConversationPlaces {
                        is_in_inbox: row.get(2)?,
                        is_in_sent: row.get(3)?,
                        is_in_spam: row.get(4)?,
                        is_in_trash: row.get(5)?,
                    },
                })
            },
        )
        .optional()
}

fn messages(connection: &Connection, key: &ThreadKey) -> rusqlite::Result<Vec<CachedMessage>> {
    query_all(
        connection,
        "SELECT message_id, received_at, body_state = 'ready', label_ids, from_address, from_name,
                subject, snippet, attachments, sender_authenticated, reply_to_address,
                to_addresses, cc_addresses, bcc_addresses, headers, body_text, body_html
         FROM mail_messages
         WHERE account_id = ?1 AND thread_id = ?2
         ORDER BY received_at, message_id",
        params![key.account_id.as_str(), key.thread_id.as_str()],
        read_message,
    )
}

fn read_message(row: &Row<'_>) -> rusqlite::Result<CachedMessage> {
    let Id(id): Id<MessageId> = row.get(0)?;
    let sent_at: EpochMs = row.get(1)?;
    let Json(label_ids): Json<Vec<LabelId>> = row.get(3)?;
    let from_address: String = row.get(4)?;
    let from_name: Option<String> = row.get(5)?;
    let subject: String = row.get(6)?;
    let attachments = row
        .get::<_, Option<Json<Vec<StoredMailAttachment>>>>(8)?
        .map_or_else(Vec::new, |Json(attachments)| attachments);
    let headers = row
        .get::<_, Option<Json<Vec<MessageHeader>>>>(14)?
        .map_or_else(Vec::new, |Json(headers)| headers);

    Ok(CachedMessage {
        has_body: row.get(2)?,
        message: ThreadMessage {
            attachments: attachments
                .iter()
                // One the text refers to by id is offered too, in case the text does not show it.
                .filter(|attachment| attachment.is_listed() || attachment.content_id.is_some())
                .map(|attachment| to_attachment_summary(attachment, &id))
                .collect(),
            bcc: addresses(row, 13)?,
            body: body(row)?,
            cc: addresses(row, 12)?,
            from: format_mailbox(from_name.as_deref(), &from_address),
            id,
            label_ids: label_ids
                .iter()
                .filter(|label_id| **label_id != SystemLabel::Unread)
                .cloned()
                .collect(),
            reply_to: row.get(10)?,
            sender_authenticated: row.get(9)?,
            sender_brand: None,
            sent_at,
            snippet: row.get(7)?,
            subject: if subject.is_empty() {
                NO_SUBJECT.to_owned()
            } else {
                subject
            },
            to: addresses(row, 11)?,
        },
        label_ids,
        source: MessageSource {
            attachments,
            from_address,
            headers,
        },
    })
}

fn addresses(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<String>> {
    let Json(addresses): Json<Vec<String>> = row.get(column)?;

    Ok((!addresses.is_empty()).then(|| addresses.join(", ")))
}

/// The HTML, or the plain text of a message without any, or whose HTML cannot be unpacked.
fn body(row: &Row<'_>) -> rusqlite::Result<MessageBody> {
    if let Some(html) = row
        .get_ref(16)?
        .as_blob_or_null()?
        .and_then(read_stored_html)
    {
        return Ok(MessageBody {
            html: Some(html),
            text: None,
        });
    }

    let text: Option<String> = row.get(15)?;

    Ok(MessageBody {
        html: None,
        text: Some(text.unwrap_or_default()),
    })
}
