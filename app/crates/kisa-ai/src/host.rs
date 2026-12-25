//! What this crate needs from the rest of the app.

use std::collections::HashSet;

use futures::future::BoxFuture;
use kisa_contracts::{
    AccountId, AiSettings, EpochMs, Label, LabelId, Reply, SearchRequest, SearchResults, ThreadKey,
    WritingStyle,
};

/// Settings, cached mail, and the one change AI makes to mail: adding a label the user already
/// has. There is deliberately no way here to send, draft, delete or mark anything.
pub trait AiHost: Send + Sync + 'static {
    fn settings(&self) -> BoxFuture<'_, Reply<AiSettings>>;

    /// In their order.
    fn writing_styles(&self) -> BoxFuture<'_, Reply<Vec<WritingStyle>>>;

    /// The `newest` emails that the account sent, as cached, latest first.
    fn sent_emails<'a>(
        &'a self,
        account_id: &'a AccountId,
        newest: usize,
    ) -> BoxFuture<'a, Reply<Vec<SentEmail>>>;

    /// Whether the user turned on categorizing this account's new conversations.
    fn categorizes_new_mail<'a>(&'a self, account_id: &'a AccountId) -> BoxFuture<'a, Reply<bool>>;

    /// A conversation as cached, with its `newest` latest messages; `None` when it is not cached.
    /// Asks no server and marks nothing read.
    fn cached_conversation<'a>(
        &'a self,
        key: &'a ThreadKey,
        newest: usize,
    ) -> BoxFuture<'a, Reply<Option<CachedConversation>>>;

    /// Searches the local index.
    fn search(&self, request: SearchRequest) -> BoxFuture<'_, Reply<SearchResults>>;

    /// The account's labels as they are now, system labels included.
    fn labels<'a>(&'a self, account_id: &'a AccountId) -> BoxFuture<'a, Reply<Vec<Label>>>;

    /// Every label on any message of the conversation.
    fn thread_labels<'a>(&'a self, key: &'a ThreadKey) -> BoxFuture<'a, Reply<HashSet<LabelId>>>;

    /// Caches the bodies a conversation is still missing. Best effort: what cannot be fetched
    /// stays missing.
    fn fetch_bodies<'a>(&'a self, key: &'a ThreadKey) -> BoxFuture<'a, ()>;

    /// Adds one label to a conversation, on the server and in the cache.
    fn add_label<'a>(
        &'a self,
        key: &'a ThreadKey,
        label_id: &'a LabelId,
    ) -> BoxFuture<'a, Reply<()>>;
}

#[derive(Clone)]
pub struct CachedConversation {
    pub subject: String,
    /// All of its messages, not only the ones given here.
    pub message_count: usize,
    /// Newest first.
    pub messages: Vec<CachedMessage>,
}

#[derive(Clone)]
pub struct CachedMessage {
    /// The plain text; `None` when it is not cached.
    pub body: Option<String>,
    pub from: String,
    pub received_at: EpochMs,
    pub subject: String,
    pub to: Vec<String>,
}

/// With all it quotes, which [`own_emails`](crate::sent_mail) takes out.
#[derive(Clone)]
pub struct SentEmail {
    pub account_id: AccountId,
    pub html: Option<String>,
    pub subject: String,
    pub text: Option<String>,
    pub to: Vec<String>,
}

kisa_contracts::redacted_debug!(SentEmail { account_id });
kisa_contracts::redacted_debug!(CachedConversation { message_count });
kisa_contracts::redacted_debug!(CachedMessage { received_at });
