//! A temporary encrypted database, and rows to put in it.

use std::sync::Arc;

use kisa_contracts::{AccountId, MessageId, ThreadId, ThreadKey, ThreadPageRequest, ThreadSummary};
use kisa_db::rusqlite::{ToSql, params};
use kisa_db::{DatabaseKey, Db, DbOptions, Lane, Mode};
use kisa_store::reads::{THREAD_PAGE_SIZE, read_thread_page};
use serde_json::{Value, json};
use tempfile::TempDir;

pub const ONE: &str = "one@example.com";
pub const TWO: &str = "two@example.com";
pub const NOW: i64 = 1_800_000_000_000;

pub struct TestDb {
    pub db: Db,
    directory: TempDir,
}

fn open_in(directory: &TempDir, mode: Mode) -> Db {
    let options = DbOptions {
        clock: Arc::new(|| NOW),
        mode,
        path: directory.path().join("mail.sqlite"),
    };

    Db::open(options, DatabaseKey::from_bytes(&[7; 32]).unwrap()).unwrap()
}

impl TestDb {
    pub fn open() -> Self {
        Self::open_with(Mode::Inline)
    }

    pub fn open_with(mode: Mode) -> Self {
        let directory = tempfile::tempdir().unwrap();

        Self {
            db: open_in(&directory, mode),
            directory,
        }
    }

    /// Closes the database and opens its file again.
    #[allow(dead_code, reason = "only the draft tests restart")]
    pub async fn restart(&mut self) {
        self.db.close().await.unwrap();
        self.db = open_in(&self.directory, Mode::Inline);
    }

    pub async fn execute(
        &self,
        sql: &'static str,
        params: impl IntoIterator<Item = Box<dyn ToSql + Send>> + Send + 'static,
    ) {
        self.db
            .write(Lane::Foreground, "Could not prepare", move |write, _| {
                write.execute(sql, kisa_db::rusqlite::params_from_iter(params))
            })
            .await
            .unwrap();
    }

    pub async fn add_account(&self, account: &'static str) {
        self.execute(
            "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect,
               email, imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
               smtp_security, sort_order, updated_at, username)
             VALUES (?1, 0, x'00', 'gmail', ?1, 'imap', 993, 'tls', 'gmail', 'smtp',
               465, 'tls', 0, 0, ?1)",
            [Box::new(account) as Box<dyn ToSql + Send>],
        )
        .await;
    }

    pub async fn add_threads(&self, threads: impl IntoIterator<Item = Thread>) {
        let threads: Vec<Thread> = threads.into_iter().collect();

        self.db
            .write(Lane::Foreground, "Could not prepare", move |write, _| {
                for thread in &threads {
                    write.execute(
                        "INSERT INTO mail_threads (account_id, attachments, from_address,
                           has_attachments, is_in_inbox, is_in_sent, is_in_spam, is_in_trash,
                           is_unread, label_ids, latest_at, latest_message_id, message_count,
                           otp_message_id, snippet, subject, thread_id, updated_at)
                         VALUES (?1, '[]', 'sender@example.com', 0, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                           'm', 1, ?9, ?10, 'Subject', ?11, 0)",
                        params![
                            thread.account,
                            thread.is_in_inbox,
                            thread.is_in_sent,
                            thread.is_in_spam,
                            thread.is_in_trash,
                            thread.is_unread,
                            json!(thread.labels).to_string(),
                            thread.latest_at,
                            thread.otp_message_id,
                            thread.snippet,
                            thread.id,
                        ],
                    )?;
                }

                Ok(())
            })
            .await
            .unwrap();
    }

    pub async fn add_messages(&self, messages: impl IntoIterator<Item = Message>) {
        let messages: Vec<Message> = messages.into_iter().collect();

        self.db
            .write(Lane::Foreground, "Could not prepare", move |write, _| {
                for message in &messages {
                    write.execute(
                        "INSERT INTO mail_messages (account_id, attachments, bcc_addresses,
                           body_html, body_state, body_text, cc_addresses, from_address, from_name,
                           headers, is_draft, is_starred, is_unread, label_ids, message_id,
                           received_at, size, snippet, subject, thread_id, to_addresses, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 0, ?11, ?12, ?13,
                           ?14, ?15, ?16, ?17, ?18, ?19, 0)",
                        params![
                            message.account,
                            message.attachments.to_string(),
                            json!(message.bcc).to_string(),
                            message.body_html,
                            message.body_state,
                            message.body_text,
                            json!(message.cc).to_string(),
                            message.from.0,
                            message.from.1,
                            message.headers.as_ref().map(Value::to_string),
                            message.is_unread,
                            json!(message.labels).to_string(),
                            message.id,
                            message.received_at,
                            message.size,
                            message.snippet,
                            message.subject,
                            message.thread_id,
                            json!(message.to).to_string(),
                        ],
                    )?;
                }

                Ok(())
            })
            .await
            .unwrap();
    }
}

pub struct Thread {
    pub account: &'static str,
    pub id: String,
    pub is_in_inbox: bool,
    pub is_in_sent: bool,
    pub is_in_spam: bool,
    pub is_in_trash: bool,
    pub is_unread: bool,
    pub labels: Vec<&'static str>,
    pub latest_at: i64,
    pub otp_message_id: Option<&'static str>,
    pub snippet: &'static str,
}

/// A read conversation, filed where its labels say.
pub fn thread(account: &'static str, id: impl Into<String>, labels: &[&'static str]) -> Thread {
    Thread {
        account,
        id: id.into(),
        is_in_inbox: labels.contains(&"INBOX"),
        is_in_sent: labels.contains(&"SENT"),
        is_in_spam: labels.contains(&"SPAM"),
        is_in_trash: labels.contains(&"TRASH"),
        is_unread: false,
        labels: labels.to_vec(),
        latest_at: 1_000,
        otp_message_id: None,
        snippet: "",
    }
}

impl Thread {
    pub fn at(self, latest_at: i64) -> Self {
        Self { latest_at, ..self }
    }

    pub fn unread(self) -> Self {
        Self {
            is_unread: true,
            ..self
        }
    }
}

pub struct Message {
    pub account: &'static str,
    pub attachments: Value,
    pub bcc: Vec<&'static str>,
    pub body_html: Option<Vec<u8>>,
    pub body_state: &'static str,
    pub body_text: Option<&'static str>,
    pub cc: Vec<&'static str>,
    pub from: (&'static str, Option<&'static str>),
    pub headers: Option<Value>,
    pub id: String,
    pub is_unread: bool,
    pub labels: Vec<&'static str>,
    pub received_at: i64,
    pub size: i64,
    pub snippet: &'static str,
    pub subject: &'static str,
    pub thread_id: String,
    pub to: Vec<&'static str>,
}

/// A read message whose body is not cached.
pub fn message(account: &'static str, id: impl Into<String>, thread_id: &str) -> Message {
    Message {
        account,
        attachments: json!([]),
        bcc: Vec::new(),
        body_html: None,
        body_state: "none",
        body_text: None,
        cc: Vec::new(),
        from: ("sender@example.com", None),
        headers: None,
        id: id.into(),
        is_unread: false,
        labels: Vec::new(),
        received_at: 1_000,
        size: 1,
        snippet: "",
        subject: "Subject",
        thread_id: thread_id.to_owned(),
        to: Vec::new(),
    }
}

pub fn account(id: &str) -> AccountId {
    AccountId::new(id).unwrap()
}

pub fn accounts(ids: &[&str]) -> Vec<AccountId> {
    ids.iter().copied().map(account).collect()
}

pub fn message_ids(ids: &[&str]) -> Vec<MessageId> {
    ids.iter().map(|id| MessageId::new(*id).unwrap()).collect()
}

pub fn key(account_id: &str, thread_id: &str) -> ThreadKey {
    ThreadKey {
        account_id: account(account_id),
        thread_id: ThreadId::new(thread_id).unwrap(),
    }
}

/// Every conversation the pages of a request give, one page after another.
pub async fn walk(test: &TestDb, mut request: ThreadPageRequest) -> Vec<ThreadSummary> {
    let mut threads = Vec::new();

    for _ in 0..20 {
        let page = read_thread_page(&test.db, request.clone()).await.unwrap();
        assert!(page.next_cursor.is_none() || page.threads.len() == THREAD_PAGE_SIZE);
        threads.extend(page.threads);
        request.cursor = page.next_cursor;

        if request.cursor.is_none() {
            return threads;
        }
    }

    panic!("the pages do not end");
}

/// Each conversation as `account:thread`.
pub fn names(threads: &[ThreadSummary]) -> Vec<String> {
    threads
        .iter()
        .map(|thread| {
            format!(
                "{}:{}",
                thread.account_id.as_str(),
                thread.thread_id.as_str()
            )
        })
        .collect()
}

pub fn ids(threads: &[ThreadSummary]) -> Vec<&str> {
    threads
        .iter()
        .map(|thread| thread.thread_id.as_str())
        .collect()
}
