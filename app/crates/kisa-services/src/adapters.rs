//! Gives each part of the app what it asks of the others.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use futures::FutureExt;
use futures::future::BoxFuture;
use kisa_accounts::{AccountOwners, AccountSignIns, WorkSuspension};
use kisa_ai::{AiHost, AiService, CachedConversation, CachedMessage, SentEmail};
use kisa_contracts::{
    AccountId, AiSettings, Label, LabelId, Reply, SearchRequest, SearchResults, ThreadId,
    ThreadKey, WritingStyle, fallback,
};
use kisa_db::Db;
use kisa_engine::{Engine, SuspendedAccount};

use kisa_engine::ports::{Categorizer, SignIns};
use kisa_mail::session::ImapAuth;
use kisa_mail::store::MailAccount;
use kisa_mail::{Fut, MailError};
use kisa_send::drafts::Drafts;
use kisa_send::scheduled::ScheduledMail;
use kisa_settings::{AccountSettingsService, load_ai_settings, load_writing_styles};
use kisa_store::reads::{read_sent_messages, read_thread_excerpt, read_thread_label_ids};

use crate::notifications::Notifications;

/// The accounts' stored sign-ins, for the engine and for sending.
pub struct StoredSignIns(pub Arc<AccountSignIns>);

impl SignIns for StoredSignIns {
    fn resolve<'a>(&'a self, account: &'a MailAccount) -> Fut<'a, Result<ImapAuth, MailError>> {
        Box::pin(self.0.resolve(&account.account_id))
    }

    fn refused<'a>(&'a self, account_id: &'a AccountId, sign_in: &'a ImapAuth) -> Fut<'a, ()> {
        Box::pin(self.0.refused(account_id, sign_in))
    }
}

/// Tells AI categorization of new conversations. AI itself needs the engine, so it is added once
/// both exist, and held weakly because it holds the engine.
pub struct Categorization {
    pub settings: Arc<AccountSettingsService>,
    pub ai: OnceLock<Weak<AiService>>,
}

impl Categorizer for Categorization {
    fn is_enabled<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, bool> {
        Box::pin(async move {
            self.settings
                .is_categorization_enabled(account_id)
                .await
                .unwrap_or(false)
        })
    }

    fn new_threads(&self, account_id: &AccountId, thread_ids: Vec<ThreadId>) {
        if let Some(ai) = self.ai.get().and_then(Weak::upgrade) {
            ai.new_conversations(account_id, &thread_ids);
        }
    }
}

/// The little of the mailbox that AI may read, and the one change it may make.
pub struct MailForAi {
    pub db: Db,
    pub engine: Engine,
    pub settings: Arc<AccountSettingsService>,
}

impl AiHost for MailForAi {
    fn settings(&self) -> BoxFuture<'_, Reply<AiSettings>> {
        load_ai_settings(&self.db).boxed()
    }

    fn writing_styles(&self) -> BoxFuture<'_, Reply<Vec<WritingStyle>>> {
        load_writing_styles(&self.db).boxed()
    }

    fn sent_emails<'a>(
        &'a self,
        account_id: &'a AccountId,
        newest: usize,
    ) -> BoxFuture<'a, Reply<Vec<SentEmail>>> {
        async move {
            let sent = read_sent_messages(&self.db, account_id, newest)
                .await
                .map_err(|error| error.what)?;

            Ok(sent
                .into_iter()
                .map(|message| SentEmail {
                    account_id: message.account_id,
                    html: message.body_html,
                    subject: message.subject,
                    text: message.body_text,
                    to: message.to,
                })
                .collect())
        }
        .boxed()
    }

    fn categorizes_new_mail<'a>(&'a self, account_id: &'a AccountId) -> BoxFuture<'a, Reply<bool>> {
        self.settings.is_categorization_enabled(account_id).boxed()
    }

    fn cached_conversation<'a>(
        &'a self,
        key: &'a ThreadKey,
        newest: usize,
    ) -> BoxFuture<'a, Reply<Option<CachedConversation>>> {
        async move {
            let excerpt = read_thread_excerpt(&self.db, key, newest)
                .await
                .map_err(|error| error.what)?;

            Ok(excerpt.map(|excerpt| CachedConversation {
                subject: excerpt.subject,
                message_count: usize::try_from(excerpt.message_count).unwrap_or(usize::MAX),
                messages: excerpt
                    .messages
                    .into_iter()
                    .map(|message| CachedMessage {
                        body: message.body_text,
                        from: message.from_address,
                        received_at: message.received_at,
                        subject: message.subject,
                        to: message.to,
                    })
                    .collect(),
            }))
        }
        .boxed()
    }

    fn search(&self, request: SearchRequest) -> BoxFuture<'_, Reply<SearchResults>> {
        async move {
            self.engine
                .search(request)
                .await
                .map_err(|error| error.to_user_error(fallback::SEARCH_MAIL))
        }
        .boxed()
    }

    fn labels<'a>(&'a self, account_id: &'a AccountId) -> BoxFuture<'a, Reply<Vec<Label>>> {
        async move {
            self.engine
                .list_labels(account_id)
                .await
                .map(|catalog| catalog.labels)
                .map_err(|error| error.to_user_error(fallback::LIST_LABELS))
        }
        .boxed()
    }

    fn thread_labels<'a>(&'a self, key: &'a ThreadKey) -> BoxFuture<'a, Reply<HashSet<LabelId>>> {
        async move {
            read_thread_label_ids(&self.db, key)
                .await
                .map_err(|error| error.what.into())
        }
        .boxed()
    }

    fn fetch_bodies<'a>(&'a self, key: &'a ThreadKey) -> BoxFuture<'a, ()> {
        async move {
            if let Err(error) = self.engine.ensure_thread_bodies(key).await {
                tracing::debug!(%error, "a new conversation is categorized without all its text");
            }
        }
        .boxed()
    }

    fn add_label<'a>(
        &'a self,
        key: &'a ThreadKey,
        label_id: &'a LabelId,
    ) -> BoxFuture<'a, Reply<()>> {
        async move {
            self.engine
                .save_thread_label(key, label_id.clone(), true)
                .await
                .map_err(|error| error.to_user_error(fallback::SET_THREAD_LABEL))
        }
        .boxed()
    }
}

/// Everything besides its settings that is kept or done for an account.
pub struct Owners {
    pub ai: Arc<AiService>,
    pub drafts: Arc<Drafts>,
    pub engine: Engine,
    pub notifications: Notifications,
    pub scheduled: Arc<ScheduledMail>,
    /// Accounts being disconnected. Only a suspended account's mail can be deleted.
    pub suspended: Arc<Mutex<HashMap<AccountId, Arc<SuspendedAccount>>>>,
}

/// Lets go of the account when it is dropped.
struct Suspended {
    account_id: AccountId,
    accounts: Arc<Mutex<HashMap<AccountId, Arc<SuspendedAccount>>>>,
}

impl Drop for Suspended {
    fn drop(&mut self) {
        // Dropped outside the lock, since that starts the account's work again.
        let suspended = self
            .accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.account_id);
        drop(suspended);
    }
}

impl AccountOwners for Owners {
    fn connected(&self, account_id: &AccountId) {
        self.engine.account_connected(account_id);
    }

    fn suspend<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, WorkSuspension> {
        Box::pin(async move {
            // The engine first, so that it announces no new conversation after AI has dropped
            // the account's.
            let suspended = Arc::new(self.engine.suspend_account(account_id).await);
            self.ai.cancel_account(account_id).await;
            self.suspended
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(account_id.clone(), suspended);

            Box::new(Suspended {
                account_id: account_id.clone(),
                accounts: Arc::clone(&self.suspended),
            }) as WorkSuspension
        })
    }

    fn forget_mail<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        Box::pin(async move {
            self.notifications.close_account(account_id);
            let suspended = self
                .suspended
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(account_id)
                .cloned()
                .ok_or(fallback::DISCONNECT_ACCOUNT)?;

            suspended
                .forget_mail()
                .await
                .map_err(|error| error.to_user_error(fallback::DISCONNECT_ACCOUNT))
        })
    }

    fn forget_scheduled_mail<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        Box::pin(async move {
            self.scheduled
                .forget_account(account_id)
                .await
                .map_err(|error| error.what.into())
        })
    }

    fn forget_drafts<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        Box::pin(async move {
            self.drafts
                .forget_account(account_id)
                .await
                .map_err(|error| error.what.into())
        })
    }
}
