//! One account on its server, with a cache of its own.

use std::sync::Arc;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use kisa_contracts::AccountProvider;
use kisa_demo::server::MemorySession;
use kisa_demo::{Demo, MemoryServer, placeholder_password};
use kisa_mail::MailError;
use kisa_mail::ids::{AccountId, LabelId, SystemLabel, ThreadId};
use kisa_mail::listing::ConversationPlaces;
use kisa_mail::mutations::{ThreadAction, apply_thread_action};
use kisa_mail::session::{ImapAuth, ImapConnectRequest};
use kisa_mail::store::{DialectKind, ThreadChanges};
use kisa_mail::sync::{DriftMemory, SyncScope, body_step, skeleton_step, sync_account};

use crate::memory_store::{CachedMessage, MemoryStore, ThreadRow};

/// 25 November 2026, 09:00 UTC.
pub const NOW: i64 = 1_795_597_200_000;

pub struct Account {
    pub dialect: DialectKind,
    pub id: AccountId,
    pub server: MemoryServer,
    pub session: MemorySession,
    pub store: Arc<MemoryStore>,
}

/// A conversation as cached, found by its subject.
pub struct Conversation {
    pub id: ThreadId,
    pub messages: Vec<CachedMessage>,
    pub row: ThreadRow,
}

impl Conversation {
    pub fn labels(&self) -> Vec<&str> {
        self.row.label_ids.iter().map(LabelId::as_str).collect()
    }

    pub fn places(&self) -> ConversationPlaces {
        self.row.places
    }

    pub fn latest(&self) -> &CachedMessage {
        self.messages.last().expect("a conversation has messages")
    }
}

impl Account {
    pub fn on(server: MemoryServer, dialect: DialectKind) -> Self {
        Self {
            dialect,
            id: server.account_id().clone(),
            session: server.session(),
            server,
            store: Arc::new(MemoryStore::default()),
        }
    }

    /// A demo account with nothing cached yet.
    pub fn unread(demo: &Demo, provider: AccountProvider) -> Self {
        let account = &demo
            .accounts
            .iter()
            .find(|account| account.account.provider == provider)
            .expect("the demo has an account on each provider")
            .account;
        let server = demo.servers.of(&account.account_id);

        Self::on(server.expect("each has a server").clone(), account.dialect)
    }

    /// A demo account with all of its mail cached.
    pub async fn connected(demo: &Demo, provider: AccountProvider) -> Self {
        let mut account = Self::unread(demo, provider);
        account.sync_all().await.expect("the account syncs");

        account
    }

    pub fn scope(&mut self) -> SyncScope<'_> {
        SyncScope::new(
            self.id.clone(),
            self.dialect,
            self.store.as_ref(),
            &mut self.session,
        )
    }

    pub fn reconnect(&mut self) {
        self.session = self.server.session();
    }

    pub async fn pass(&mut self) -> Result<ThreadChanges, MailError> {
        sync_account(&mut self.scope()).await
    }

    /// A background pass, which holds the cache against the server's counts.
    pub async fn pass_checking(&mut self, drift: &mut DriftMemory) {
        let mut scope = self.scope();
        scope.drift = Some(drift);
        sync_account(&mut scope).await.expect("the pass ends");
    }

    /// Everything the account's server holds, with its bodies.
    pub async fn sync_all(&mut self) -> Result<(), MailError> {
        self.pass().await?;
        while skeleton_step(&mut self.scope()).await?.is_some() {}
        while body_step(&mut self.scope(), None).await?.is_some() {}

        Ok(())
    }

    pub async fn act(&mut self, thread: &ThreadId, action: ThreadAction) {
        apply_thread_action(&mut self.scope(), std::slice::from_ref(thread), action)
            .await
            .expect("the server takes the change");
    }

    pub async fn set_label(&mut self, thread: &ThreadId, label: impl Into<LabelId>, applied: bool) {
        let label_id = label.into();
        self.act(thread, ThreadAction::SetLabel { label_id, applied })
            .await;
    }

    /// Every cached message, oldest first.
    pub fn messages(&self) -> Vec<CachedMessage> {
        let mut messages = self.store.messages(&self.id);
        messages.sort_by_key(|message| message.metadata.received_at);
        messages
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        self.store
            .threads(&self.id)
            .into_iter()
            .map(|(id, row)| {
                let mut messages = self.messages();
                messages.retain(|message| message.metadata.thread_id == id);

                Conversation { id, messages, row }
            })
            .collect()
    }

    pub fn conversation(&self, subject: &str) -> Conversation {
        self.conversations()
            .into_iter()
            .find(|one| without_reply_mark(&one.messages[0].metadata.subject) == subject)
            .unwrap_or_else(|| panic!("no conversation {subject}"))
    }

    pub fn is_unread(&self, subject: &str) -> bool {
        self.conversation(subject)
            .labels()
            .contains(&SystemLabel::Unread.as_str())
    }
}

pub fn without_reply_mark(subject: &str) -> &str {
    subject.strip_prefix("Re: ").unwrap_or(subject)
}

pub fn password() -> ImapAuth {
    ImapAuth::Password {
        user: "maya".to_owned(),
        password: placeholder_password(),
    }
}

pub fn connect_request(demo: &Demo, index: usize) -> ImapConnectRequest {
    let account = &demo.accounts[index].account;

    ImapConnectRequest {
        account_id: account.account_id.clone(),
        auth: password(),
        server: account.imap.clone(),
    }
}

/// A message as Kisa's composer writes one, with a text part in base64.
pub fn composed(id: &str, subject: &str, references: &[&str], text: &str) -> Vec<u8> {
    let subject = BASE64_STANDARD.encode(subject);
    let references: Vec<String> = references.iter().map(|id| format!("<{id}>")).collect();
    let answered = references.last().map_or(String::new(), |last| {
        format!(
            "In-Reply-To: {last}\r\nReferences: {}\r\n",
            references.join("\r\n ")
        )
    });

    format!(
        "Date: Wed, 25 Nov 2026 09:00:00 +0000\r\n\
         From: \"Maya Lindqvist\" <maya@fernhill.example>\r\n\
         To: \"Raman, Priya\" <priya@tidewater.example>,\r\n =?UTF-8?B?Wm/Dqw==?=\r\n <zoe@tidewater.example>\r\n\
         Subject: =?UTF-8?B?{subject}?=\r\n\
         Message-ID: <{id}>\r\n\
         {answered}\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/alternative;\r\n boundary=\"alt_1\"\r\n\r\n\
         --alt_1\r\n\
         Content-Type: text/plain; charset=UTF-8\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n\
         {}\r\n\
         --alt_1--\r\n",
        BASE64_STANDARD.encode(text)
    )
    .into_bytes()
}
