//! How a write of copies reaches the messages and conversations they belong to. Everything here
//! runs inside the transaction of that write, so a list never shows a half-applied change.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::LazyLock;

use kisa_contracts::EpochMs;
use kisa_mail::ids::{AccountId, LabelId, MessageId, SystemLabel, ThreadId};
use kisa_mail::listing::{Labelled, conversation_places, labels_of_copies, listed_messages};
use kisa_mail::store::ThreadChanges;
use kisa_text::collate::locale_compare;
use rusqlite::{Transaction, params};
use serde::Serialize;

use crate::message_content::StoredMailAttachment;
use crate::sql::{ID_CHUNK_SIZE, Id, Json, execute, query_all, stored_code_state, to_json, upsert};

const SYSTEM_LABEL_ORDER: [SystemLabel; 8] = [
    SystemLabel::Inbox,
    SystemLabel::Unread,
    SystemLabel::Starred,
    SystemLabel::Important,
    SystemLabel::Sent,
    SystemLabel::Draft,
    SystemLabel::Spam,
    SystemLabel::Trash,
];

/// System labels first in a fixed order, then user labels by name, each once. Stored label lists
/// are in this order and compared in it, so another order would rewrite every row once.
pub fn sort_labels(labels: impl IntoIterator<Item = LabelId>) -> Vec<LabelId> {
    let rank = |label: &LabelId| {
        SYSTEM_LABEL_ORDER
            .iter()
            .position(|system| label == system)
            .unwrap_or(usize::MAX)
    };
    let mut labels = unique(labels);
    labels.sort_by(|left, right| {
        rank(left)
            .cmp(&rank(right))
            .then_with(|| locale_compare(left.as_str(), right.as_str()))
    });

    labels
}

/// Each item once, in the order they first come.
pub(crate) fn unique<T: Clone + Eq + Hash>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = HashSet::new();

    items
        .into_iter()
        .filter(|item| seen.insert(item.clone()))
        .collect()
}

/// Which conversations [`recompute_messages`] gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThreadsOf {
    /// Those of every message it looked at.
    LookedAt,
    /// Only those of the messages whose labels it changed.
    Relabelled,
}

/// A message's labels are what the copies it is listed by give it: see
/// [`labels_of_copies`]. A message with no copy left keeps empty labels until orphans are
/// collected.
pub(crate) fn recompute_messages(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    message_ids: Vec<MessageId>,
    now: EpochMs,
    threads_of: ThreadsOf,
) -> rusqlite::Result<Vec<ThreadId>> {
    /// The columns named here must not include one the full-text index reads: naming it fires the
    /// trigger that tokenizes the body again.
    const RELABEL: &str = "WITH changed AS MATERIALIZED (
      SELECT value ->> 'message_id' AS message_id, value ->> 'label_ids' AS label_ids,
        value ->> 'is_draft' AS is_draft, value ->> 'is_starred' AS is_starred,
        value ->> 'is_unread' AS is_unread
      FROM json_each(?3)
    )
    UPDATE mail_messages
    SET label_ids = changed.label_ids, is_draft = changed.is_draft,
      is_starred = changed.is_starred, is_unread = changed.is_unread, updated_at = ?2
    FROM changed
    WHERE mail_messages.account_id = ?1 AND mail_messages.message_id = changed.message_id";

    #[derive(Serialize)]
    struct Relabelled {
        message_id: MessageId,
        is_draft: bool,
        is_starred: bool,
        is_unread: bool,
        label_ids: Json<Vec<LabelId>>,
    }

    let mut threads = Vec::new();

    for ids in unique(message_ids).chunks(ID_CHUNK_SIZE) {
        let ids = to_json(ids);
        let mut copies: HashMap<MessageId, Vec<Vec<LabelId>>> = HashMap::new();

        for (message_id, label_ids) in query_all(
            transaction,
            "SELECT message_id, label_ids FROM mail_message_locations
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), ids],
            |row| Ok((row.get::<_, Id<_>>(0)?.0, row.get::<_, Json<_>>(1)?.0)),
        )? {
            copies.entry(message_id).or_default().push(label_ids);
        }

        let messages = query_all(
            transaction,
            "SELECT message_id, thread_id, label_ids FROM mail_messages
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), ids],
            |row| {
                Ok((
                    row.get::<_, Id<MessageId>>(0)?.0,
                    row.get::<_, Id<ThreadId>>(1)?.0,
                    row.get::<_, Json<Vec<LabelId>>>(2)?.0,
                ))
            },
        )?;
        let mut relabelled = Vec::new();

        for (message_id, thread_id, current) in messages {
            let held = copies.get(&message_id).map_or(&[][..], Vec::as_slice);
            let labels = sort_labels(labels_of_copies(held));
            let is_relabelled = labels != current;

            if is_relabelled || threads_of == ThreadsOf::LookedAt {
                threads.push(thread_id);
            }

            if is_relabelled {
                relabelled.push(Relabelled {
                    message_id,
                    is_draft: labels.is_in(SystemLabel::Draft),
                    is_starred: labels.is_in(SystemLabel::Starred),
                    is_unread: labels.is_in(SystemLabel::Unread),
                    label_ids: Json(labels),
                });
            }
        }

        if !relabelled.is_empty() {
            execute(
                transaction,
                RELABEL,
                params![account_id.as_str(), now, to_json(&relabelled)],
            )?;
        }
    }

    Ok(unique(threads))
}

/// A message as its conversation's row needs it.
struct ThreadMessage {
    attachments: Vec<StoredMailAttachment>,
    /// `None` while not known.
    has_code: Option<bool>,
    from_address: String,
    from_name: Option<String>,
    is_unread: bool,
    label_ids: Vec<LabelId>,
    message_id: MessageId,
    received_at: EpochMs,
    snippet: String,
    subject: String,
}

impl Labelled for ThreadMessage {
    fn label_ids(&self) -> &[LabelId] {
        &self.label_ids
    }
}

/// An attachment in a conversation's row, with the message it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAttachment {
    #[serde(flatten)]
    pub attachment: StoredMailAttachment,
    pub message_id: MessageId,
}

/// A row of `mail_threads`, each field named as its column.
#[derive(Serialize)]
struct ThreadRow<'a> {
    account_id: &'a AccountId,
    attachments: Json<Vec<ThreadAttachment>>,
    from_address: &'a str,
    from_name: Option<&'a str>,
    has_attachments: bool,
    is_in_inbox: bool,
    is_in_sent: bool,
    is_in_spam: bool,
    is_in_trash: bool,
    is_unread: bool,
    label_ids: Json<Vec<LabelId>>,
    latest_at: EpochMs,
    latest_message_id: &'a MessageId,
    message_count: usize,
    otp_message_id: Option<&'a MessageId>,
    snippet: &'a str,
    spam_added_at: Option<EpochMs>,
    subject: &'a str,
    thread_id: &'a ThreadId,
    updated_at: EpochMs,
}

static SAVE_THREADS: LazyLock<String> = LazyLock::new(|| {
    let kept = [
        "attachments",
        "from_address",
        "from_name",
        "has_attachments",
        "is_in_inbox",
        "is_in_sent",
        "is_in_spam",
        "is_in_trash",
        "is_unread",
        "label_ids",
        "latest_at",
        "latest_message_id",
        "message_count",
        "otp_message_id",
        "snippet",
        "spam_added_at",
        "subject",
        "updated_at",
    ];

    upsert("mail_threads", &["account_id", "thread_id"], &kept, &[])
});

/// Rebuilds the list projection of each conversation from its messages, and deletes the projection
/// of one that has none left.
pub(crate) fn recompute_threads(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    thread_ids: Vec<ThreadId>,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let mut changes = ThreadChanges::default();

    for ids in unique(thread_ids).chunks(ID_CHUNK_SIZE) {
        let conversations = read_conversations(transaction, account_id, ids)?;
        let existing: HashMap<ThreadId, Option<EpochMs>> = query_all(
            transaction,
            "SELECT thread_id, spam_added_at FROM mail_threads
             WHERE account_id = ?1 AND thread_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), to_json(ids)],
            |row| Ok((row.get::<_, Id<_>>(0)?.0, row.get(1)?)),
        )?
        .into_iter()
        .collect();
        let with_messages: HashSet<&ThreadId> = conversations.iter().map(|(id, _)| id).collect();
        let emptied: Vec<ThreadId> = ids
            .iter()
            .filter(|id| !with_messages.contains(id) && existing.contains_key(*id))
            .cloned()
            .collect();

        if !emptied.is_empty() {
            execute(
                transaction,
                "DELETE FROM mail_threads
                 WHERE account_id = ?1 AND thread_id IN (SELECT value FROM json_each(?2))",
                params![account_id.as_str(), to_json(&emptied)],
            )?;
            changes.removed.extend(emptied);
        }

        let rows: Vec<ThreadRow<'_>> = conversations
            .iter()
            .filter_map(|(thread_id, messages)| {
                let spam_added_at = existing.get(thread_id).copied().flatten();

                thread_row(account_id, thread_id, messages, spam_added_at, now)
            })
            .collect();

        if !rows.is_empty() {
            execute(transaction, &SAVE_THREADS, params![to_json(&rows)])?;
        }

        changes
            .changed
            .extend(conversations.into_iter().map(|(thread_id, _)| thread_id));
    }

    Ok(changes)
}

/// The messages of these conversations, oldest first. The conversations are in the order of their
/// oldest message.
fn read_conversations(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    thread_ids: &[ThreadId],
) -> rusqlite::Result<Vec<(ThreadId, Vec<ThreadMessage>)>> {
    let messages = query_all(
        transaction,
        concat!(
            "SELECT thread_id, attachments, from_address, from_name, is_unread, label_ids,
               message_id, received_at, snippet, subject, ",
            stored_code_state!(),
            " FROM mail_messages
             WHERE account_id = ?1 AND thread_id IN (SELECT value FROM json_each(?2))
             ORDER BY received_at, message_id"
        ),
        params![account_id.as_str(), to_json(thread_ids)],
        |row| {
            let attachments: Option<Json<Vec<StoredMailAttachment>>> = row.get(1)?;

            Ok((
                row.get::<_, Id<ThreadId>>(0)?.0,
                ThreadMessage {
                    attachments: attachments.map(|json| json.0).unwrap_or_default(),
                    from_address: row.get(2)?,
                    from_name: row.get(3)?,
                    is_unread: row.get(4)?,
                    label_ids: row.get::<_, Json<_>>(5)?.0,
                    message_id: row.get::<_, Id<_>>(6)?.0,
                    received_at: row.get(7)?,
                    snippet: row.get(8)?,
                    subject: row.get(9)?,
                    has_code: row.get(10)?,
                },
            ))
        },
    )?;
    let mut places: HashMap<ThreadId, usize> = HashMap::new();
    let mut conversations: Vec<(ThreadId, Vec<ThreadMessage>)> = Vec::new();

    for (thread_id, message) in messages {
        let place = *places.entry(thread_id.clone()).or_insert_with(|| {
            conversations.push((thread_id, Vec::new()));
            conversations.len() - 1
        });
        conversations[place].1.push(message);
    }

    Ok(conversations)
}

/// `messages` are oldest first. The subject is the first listed message's, the sender and the time
/// the last one's.
fn thread_row<'a>(
    account_id: &'a AccountId,
    thread_id: &'a ThreadId,
    messages: &'a [ThreadMessage],
    spam_added_at: Option<EpochMs>,
    now: EpochMs,
) -> Option<ThreadRow<'a>> {
    let listed = listed_messages(messages);
    let (first, latest) = (listed.first()?, listed.last()?);
    let places = conversation_places(messages);

    let attachments: Vec<ThreadAttachment> = listed
        .iter()
        .flat_map(|message| {
            message
                .attachments
                .iter()
                .filter(|attachment| attachment.is_listed())
                .map(|attachment| ThreadAttachment {
                    attachment: attachment.clone(),
                    message_id: message.message_id.clone(),
                })
        })
        .collect();

    // Never offer an older code while a newer message is still being checked.
    let otp_message_id = listed
        .iter()
        .rev()
        .find(|message| message.has_code != Some(false))
        .filter(|message| message.has_code == Some(true))
        .map(|message| &message.message_id);

    Some(ThreadRow {
        account_id,
        has_attachments: !attachments.is_empty(),
        attachments: Json(attachments),
        from_address: &latest.from_address,
        from_name: latest.from_name.as_deref(),
        is_in_inbox: places.is_in_inbox,
        is_in_sent: places.is_in_sent,
        is_in_spam: places.is_in_spam,
        is_in_trash: places.is_in_trash,
        is_unread: listed.iter().any(|message| message.is_unread),
        label_ids: Json(sort_labels(
            listed
                .iter()
                .flat_map(|message| message.label_ids.iter().cloned()),
        )),
        latest_at: latest.received_at,
        latest_message_id: &latest.message_id,
        message_count: listed.len(),
        otp_message_id,
        snippet: listed
            .iter()
            .rev()
            .map(|message| message.snippet.as_str())
            .find(|snippet| !snippet.is_empty())
            .unwrap_or_default(),
        spam_added_at: places.is_in_spam.then(|| spam_added_at.unwrap_or(now)),
        subject: &first.subject,
        thread_id,
        updated_at: now,
    })
}

/// Gives these messages the labels of their copies, and rebuilds the rows of their conversations
/// and of `more_threads`.
pub(crate) fn recompute_from_messages(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    message_ids: Vec<MessageId>,
    more_threads: Vec<ThreadId>,
    now: EpochMs,
) -> rusqlite::Result<ThreadChanges> {
    let mut threads = recompute_messages(
        transaction,
        account_id,
        message_ids,
        now,
        ThreadsOf::LookedAt,
    )?;
    threads.extend(more_threads);

    recompute_threads(transaction, account_id, threads, now)
}
