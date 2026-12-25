//! The SQLite store with the test methods of `kisa-mail`'s cache in memory: reading rows back, and
//! damaging the cache in ways only a lost write could.

use std::collections::{BTreeMap, HashMap};

use kisa_db::rusqlite::{self, Row, params};
use kisa_mail::ids::{AccountId, LabelId, MessageId, ThreadId, Uid, UidValidity};
use kisa_mail::listing::ConversationPlaces;
use kisa_mail::store::{
    BodyCandidate, BodyCandidateQuery, CopyOrigin, LabelRename, LocationChange, MailAccount,
    MailAddress, MailStore, MailboxBatch, MailboxCounts, MailboxProgress, MailboxRecord,
    MessageBodies, MessageLocation, MessageMetadata, MessagePart, MessagePartKind,
    MessageStructure, StoredAttachment, TakenCopies, ThreadChanges, ThreadLocation, UserLabel,
};
use kisa_mail::{Fut, MailError};
use kisa_store::message_content::{StoredMailAttachment, read_stored_html};
use kisa_store::store::SqliteMailStore;
use serde::de::DeserializeOwned;

use super::database::TestDb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyState {
    Failed,
    None,
    Ready,
}

#[derive(Clone)]
pub struct CachedMessage {
    pub body: BodyState,
    pub html: Option<String>,
    pub label_ids: Vec<LabelId>,
    pub metadata: MessageMetadata,
    /// Only its attachments are kept.
    pub structure: Option<MessageStructure>,
    /// `None` beside HTML: what is kept then is the text derived from it.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedCopy {
    pub location: MessageLocation,
    pub path: String,
    pub uid_validity: UidValidity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRow {
    pub is_unread: bool,
    pub label_ids: Vec<LabelId>,
    pub message_count: usize,
    pub places: ConversationPlaces,
}

pub struct MemoryStore {
    database: TestDb,
    store: SqliteMailStore,
}

impl Default for MemoryStore {
    fn default() -> Self {
        let database = TestDb::open();
        // Counts every row of these tables a statement writes, whether or not it changed.
        database.write(|transaction| {
            transaction
                .execute_batch("CREATE TEMP TABLE written (account_id TEXT NOT NULL) STRICT")?;

            for table in ["mail_message_locations", "mail_messages", "mail_threads"] {
                for (event, row) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
                    transaction.execute_batch(&format!(
                        "CREATE TEMP TRIGGER count_{table}_{event} AFTER {event} ON main.{table}
                         BEGIN INSERT INTO written VALUES ({row}.account_id); END"
                    ))?;
                }
            }

            Ok(())
        });

        Self {
            store: database.store(),
            database,
        }
    }
}

// ---------------------------------------------------------------- Rows

fn json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;

    Ok(serde_json::from_str(&text).expect("stored JSON"))
}

fn id<T: TryFrom<String, Error: std::fmt::Debug>>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    Ok(T::try_from(row.get::<_, String>(column)?).expect("a stored id"))
}

fn decimal(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<u64>> {
    let text: Option<String> = row.get(column)?;

    Ok(text.map(|text| text.parse().expect("a stored number")))
}

fn read_message(row: &Row<'_>) -> rusqlite::Result<CachedMessage> {
    let attachments: Option<String> = row.get("attachments")?;
    let html: Option<Vec<u8>> = row.get("body_html")?;
    let html = html.map(|stored| read_stored_html(&stored).expect("stored HTML"));
    let body: String = row.get("body_state")?;

    Ok(CachedMessage {
        body: match body.as_str() {
            "failed" => BodyState::Failed,
            "none" => BodyState::None,
            "ready" => BodyState::Ready,
            other => panic!("an unknown body state: {other}"),
        },
        label_ids: json(row, "label_ids")?,
        metadata: MessageMetadata {
            bcc: json(row, "bcc_addresses")?,
            cc: json(row, "cc_addresses")?,
            first_reference: row.get("first_reference")?,
            from: MailAddress {
                address: row.get("from_address")?,
                name: row.get("from_name")?,
            },
            in_reply_to: row.get("in_reply_to")?,
            message_id: id(row, "message_id")?,
            otp_headers: None,
            received_at: row.get("received_at")?,
            reply_to: row.get("reply_to_address")?,
            rfc822_message_id: row.get("rfc822_message_id")?,
            sent_at: row.get("sent_at")?,
            size: row.get::<_, i64>("size")?.try_into().expect("a size"),
            subject: row.get("subject")?,
            thread_id: id(row, "thread_id")?,
            to: json(row, "to_addresses")?,
        },
        structure: attachments.map(|attachments| structure(&attachments)),
        text: match html {
            Some(_) => None,
            None => row.get("body_text")?,
        },
        html,
    })
}

fn structure(attachments: &str) -> MessageStructure {
    let stored: Vec<StoredMailAttachment> =
        serde_json::from_str(attachments).expect("stored attachments");
    let attachments = stored
        .into_iter()
        .map(|attachment| MessagePart {
            charset: None,
            content_id: attachment.content_id,
            disposition: None,
            encoding: attachment.encoding,
            filename: attachment.filename,
            kind: MessagePartKind::Attachment,
            mime_type: attachment.media_type,
            parts: Vec::new(),
            section: attachment.section,
            size: attachment.size,
        })
        .collect();

    MessageStructure {
        attachments,
        bodies: Vec::new(),
        root: MessagePart {
            charset: None,
            content_id: None,
            disposition: None,
            encoding: None,
            filename: String::new(),
            kind: MessagePartKind::Container,
            mime_type: String::new(),
            parts: Vec::new(),
            section: String::new(),
            size: 0,
        },
        truncated: false,
    }
}

impl MemoryStore {
    pub fn database(&self) -> &TestDb {
        &self.database
    }

    fn rows<T: Send + 'static>(
        &self,
        account_id: &AccountId,
        sql: &'static str,
        read: impl Fn(&Row<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Vec<T> {
        let account_id = account_id.clone();

        self.database.read(move |connection| {
            connection
                .prepare(sql)?
                .query_map([account_id.as_str()], |row| read(row))?
                .collect()
        })
    }

    // ------------------------------------------------------------ reading back

    pub fn thread(&self, account_id: &AccountId, thread_id: &str) -> Option<ThreadRow> {
        self.threads(account_id).remove(thread_id)
    }

    pub fn threads(&self, account_id: &AccountId) -> BTreeMap<ThreadId, ThreadRow> {
        self.rows(
            account_id,
            "SELECT * FROM mail_threads WHERE account_id = ?1",
            |row| {
                Ok((
                    id(row, "thread_id")?,
                    ThreadRow {
                        is_unread: row.get("is_unread")?,
                        label_ids: json(row, "label_ids")?,
                        message_count: row
                            .get::<_, i64>("message_count")?
                            .try_into()
                            .expect("a count"),
                        places: ConversationPlaces {
                            is_in_inbox: row.get("is_in_inbox")?,
                            is_in_sent: row.get("is_in_sent")?,
                            is_in_spam: row.get("is_in_spam")?,
                            is_in_trash: row.get("is_in_trash")?,
                        },
                    },
                ))
            },
        )
        .into_iter()
        .collect()
    }

    pub fn message(&self, account_id: &AccountId, message_id: &str) -> Option<CachedMessage> {
        self.messages(account_id)
            .into_iter()
            .find(|message| message.metadata.message_id.as_str() == message_id)
    }

    pub fn messages(&self, account_id: &AccountId) -> Vec<CachedMessage> {
        self.rows(
            account_id,
            "SELECT * FROM mail_messages WHERE account_id = ?1 ORDER BY message_id",
            read_message,
        )
    }

    /// By mailbox, then UID.
    pub fn copies(&self, account_id: &AccountId) -> Vec<CachedCopy> {
        self.rows(
            account_id,
            "SELECT * FROM mail_message_locations WHERE account_id = ?1
             ORDER BY mailbox_path, uid",
            |row| {
                Ok(CachedCopy {
                    location: MessageLocation {
                        flags: json(row, "flags")?,
                        label_ids: json(row, "label_ids")?,
                        message_id: id(row, "message_id")?,
                        modseq: decimal(row, "modseq")?,
                        uid: row.get("uid")?,
                    },
                    path: row.get("mailbox_path")?,
                    uid_validity: decimal(row, "uid_validity")?.expect("a UIDVALIDITY"),
                })
            },
        )
    }

    /// The cached UIDs of a mailbox, ascending.
    pub fn uids_in(&self, account_id: &AccountId, path: &str) -> Vec<Uid> {
        self.copies(account_id)
            .into_iter()
            .filter(|copy| copy.path == path)
            .map(|copy| copy.location.uid)
            .collect()
    }

    pub fn mailboxes(&self, account_id: &AccountId) -> Vec<MailboxRecord> {
        use futures::FutureExt;

        let mut mailboxes = self
            .store
            .get_mailboxes(account_id)
            .now_or_never()
            .expect("jobs run at once")
            .expect("the mailboxes are read");
        mailboxes.sort_by(|left, right| left.path.cmp(&right.path));

        mailboxes
    }

    pub fn user_labels(&self, account_id: &AccountId) -> Vec<UserLabel> {
        self.rows(
            account_id,
            "SELECT * FROM mail_labels WHERE account_id = ?1 AND kind = 'user' ORDER BY rowid",
            |row| {
                Ok(UserLabel {
                    id: id(row, "label_id")?,
                    name: row.get("name")?,
                    path: row.get("mailbox_path")?,
                })
            },
        )
    }

    pub fn writes(&self, account_id: &AccountId) -> usize {
        let account_id = account_id.clone();

        // The counts are on the connection that writes.
        self.database.write(move |transaction| {
            transaction.query_row(
                "SELECT count(*) FROM written WHERE account_id = ?1",
                [account_id.as_str()],
                |row| {
                    let count: i64 = row.get(0)?;

                    Ok(count.try_into().expect("a count"))
                },
            )
        })
    }

    // ------------------------------------------------------------ damage

    /// Loses the copies of a mailbox at these UIDs, as a write that never happened would.
    pub fn lose_copies(&self, account_id: &AccountId, path: &str, lost: impl Fn(Uid) -> bool) {
        for uid in self.uids_in(account_id, path) {
            if lost(uid) {
                let (account_id, path) = (account_id.clone(), path.to_owned());
                self.database.write(move |transaction| {
                    transaction.execute(
                        "DELETE FROM mail_message_locations
                         WHERE account_id = ?1 AND mailbox_path = ?2 AND uid = ?3",
                        params![account_id.as_str(), path, uid],
                    )
                });
            }
        }
    }

    /// Adds a copy the server does not have: the one at `like`, again under `uid`.
    pub fn add_ghost_copy(&self, account_id: &AccountId, path: &str, like: Uid, uid: Uid) {
        let (account_id, path) = (account_id.clone(), path.to_owned());
        let added = self.database.write(move |transaction| {
            transaction.execute(
                "INSERT INTO mail_message_locations
                   (account_id, mailbox_path, uid, flags, label_ids, message_id, modseq,
                    uid_validity, updated_at)
                 SELECT account_id, mailbox_path, ?4, flags, label_ids, message_id, modseq,
                   uid_validity, updated_at
                 FROM mail_message_locations
                 WHERE account_id = ?1 AND mailbox_path = ?2 AND uid = ?3",
                params![account_id.as_str(), path, like, uid],
            )
        });
        assert_eq!(added, 1, "a cached copy");
    }

    pub fn set_skeleton_floor(&self, account_id: &AccountId, path: &str, floor: Uid) {
        let (account_id, path) = (account_id.clone(), path.to_owned());
        let changed = self.database.write(move |transaction| {
            transaction.execute(
                "UPDATE mail_mailboxes SET skeleton_floor = ?3 WHERE account_id = ?1 AND path = ?2",
                params![account_id.as_str(), path, floor],
            )
        });
        assert_eq!(changed, 1, "a cached mailbox");
    }
}

// ---------------------------------------------------------------- The port

/// Every method is the SQLite store's own.
macro_rules! forward {
    ($($name:ident($($argument:ident: $type:ty),*) -> $answer:ty;)+) => {
        impl MailStore for MemoryStore {$(
            fn $name<'a>(
                &'a self,
                account_id: &'a AccountId,
                $($argument: $type),*
            ) -> Fut<'a, $answer> {
                self.store.$name(account_id, $($argument),*)
            }
        )+}
    };
}

type Answer<T> = Result<T, MailError>;

forward! {
    apply_location_changes(
        path: &'a str,
        changes: Vec<LocationChange>,
        progress: MailboxProgress
    ) -> Answer<ThreadChanges>;
    apply_mailbox_batch(batch: MailboxBatch) -> Answer<ThreadChanges>;
    body_candidates(query: BodyCandidateQuery) -> Answer<Vec<BodyCandidate>>;
    clear_account() -> Answer<()>;
    collect_orphans() -> Answer<ThreadChanges>;
    copy_origins(message_ids: &'a [MessageId]) -> HashMap<MessageId, TakenCopies>;
    find_attachment(
        message_id: &'a MessageId,
        section: &'a str
    ) -> Answer<Option<StoredAttachment>>;
    forget_copy_origins(message_ids: &'a [MessageId]) -> ();
    get_account() -> Answer<Option<MailAccount>>;
    get_mailboxes() -> Answer<Vec<MailboxRecord>>;
    location_uids(path: &'a str, from: Option<Uid>) -> Answer<Vec<Uid>>;
    mailbox_counts(path: &'a str) -> Answer<MailboxCounts>;
    relist_hidden() -> Answer<ThreadChanges>;
    remember_copy_origins(
        moved: &'a [MessageId],
        origins: &'a [CopyOrigin],
        held_in: &'a str
    ) -> ();
    remove_label(label_id: &'a LabelId) -> Answer<ThreadChanges>;
    remove_locations(path: &'a str, uids: Vec<Uid>) -> Answer<ThreadChanges>;
    remove_messages_without_copies(message_ids: Vec<MessageId>) -> Answer<ThreadChanges>;
    rename_label(rename: LabelRename) -> Answer<ThreadChanges>;
    replace_mailboxes(
        mailboxes: Vec<MailboxRecord>,
        labels: Vec<UserLabel>
    ) -> Answer<ThreadChanges>;
    reset_mailbox(path: &'a str, progress: MailboxProgress) -> Answer<ThreadChanges>;
    save_bodies(bodies: Vec<MessageBodies>) -> Answer<ThreadChanges>;
    thread_body_candidates(thread_id: &'a ThreadId) -> Answer<Vec<BodyCandidate>>;
    message_locations(message_ids: &'a [MessageId]) -> Answer<Vec<ThreadLocation>>;
    thread_locations(thread_ids: &'a [ThreadId]) -> Answer<Vec<ThreadLocation>>;
    uid_window_start(path: &'a str, below: Uid, count: u32) -> Answer<Option<Uid>>;
}
