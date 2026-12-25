//! What the engine keeps for one account, and a connection of its to work with.

use std::sync::{Arc, Mutex, PoisonError};

use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::store::MailAccount;
use kisa_mail::sync::{DriftMemory, SyncScope};
use kisa_store::inline_images::InlineImageClearing;
use kisa_store::store::SqliteMailStore;
use tokio::sync::OwnedMutexGuard;

use crate::Engine;
use crate::changes::ChangeQueue;
use crate::publish::Announcer;
use crate::sessions::{Lease, SessionLane};

/// Kept while the app runs, and dropped when the account is disconnected.
#[derive(Default)]
pub(crate) struct AccountState {
    /// Background sync and the user's changes both rewrite an account's cached copies from what
    /// they last saw on the server. Taking turns keeps a view read before a change from undoing
    /// what the change just cached.
    pub cache_lock: Arc<tokio::sync::Mutex<()>>,
    pub changes: ChangeQueue,
    /// Counts that could not be reconciled. They are compared again after a restart.
    pub drift: tokio::sync::Mutex<DriftMemory>,
    pub inline_image_clearing: Mutex<Option<InlineImageClearing>>,
}

/// The account's cache is not written by others while this is held.
#[must_use = "the turn ends when it is dropped"]
pub struct CacheTurn(#[expect(dead_code, reason = "held, not read")] OwnedMutexGuard<()>);

/// One of an account's connections, in use. End it with [`finish`](Self::finish): one that is only
/// dropped, as when its work is cancelled, costs its connection.
pub struct AccountSession {
    account: MailAccount,
    announcer: Announcer,
    lease: Lease,
    state: Arc<AccountState>,
    store: SqliteMailStore,
}

impl AccountSession {
    /// For work that holds the account's [`CacheTurn`] itself wherever it writes cached copies.
    pub fn scope(&mut self) -> SyncScope<'_> {
        SyncScope {
            account_id: self.account.account_id.clone(),
            cache_lock: None,
            dialect: self.account.dialect,
            drift: None,
            observer: Some(&self.announcer),
            session: self.lease.session(),
            store: &self.store,
        }
    }

    /// For work that runs too long to keep the user's changes out, and takes a turn for each step.
    pub(crate) fn scope_taking_turns(&mut self) -> SyncScope<'_> {
        SyncScope {
            account_id: self.account.account_id.clone(),
            cache_lock: Some(&self.state.cache_lock),
            dialect: self.account.dialect,
            drift: None,
            observer: Some(&self.announcer),
            session: self.lease.session(),
            store: &self.store,
        }
    }

    /// Ends the work with what came of it, which decides whether the connection is used again.
    pub async fn finish<T>(self, ended: Result<T, MailError>) -> Result<T, MailError> {
        self.lease.settle(ended).await
    }
}

impl Engine {
    /// The connection for what the user waits for. Take the [`cache_turn`](Self::cache_turn) after
    /// it, never before.
    pub async fn foreground_session(
        &self,
        account: &MailAccount,
    ) -> Result<AccountSession, MailError> {
        self.session(account, SessionLane::Foreground).await
    }

    pub(crate) async fn session(
        &self,
        account: &MailAccount,
        lane: SessionLane,
    ) -> Result<AccountSession, MailError> {
        let store = match lane {
            SessionLane::Foreground => &self.0.store,
            SessionLane::Background | SessionLane::Watch => &self.0.background_store,
        };

        Ok(AccountSession {
            account: account.clone(),
            announcer: Announcer::new(self.clone(), account.account_id.clone()),
            lease: self.0.sessions.lease(account, lane).await?,
            state: self.account_state(&account.account_id),
            store: store.clone(),
        })
    }

    pub async fn cache_turn(&self, account_id: &AccountId) -> CacheTurn {
        let lock = Arc::clone(&self.account_state(account_id).cache_lock);

        CacheTurn(lock.lock_owned().await)
    }

    pub(crate) fn account_state(&self, account_id: &AccountId) -> Arc<AccountState> {
        let mut accounts = self
            .0
            .accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        Arc::clone(accounts.entry(account_id.clone()).or_default())
    }
}
