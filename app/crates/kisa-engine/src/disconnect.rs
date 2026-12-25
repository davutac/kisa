//! Removing an account's mail.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kisa_contracts::KisaEvent;
use kisa_mail::ids::AccountId;
use kisa_mail::store::MailStore;

use crate::Engine;
use crate::error::EngineError;
use crate::supervisor::Suspension;

/// An account whose work has all ended and cannot start again while this lives, so that what is
/// kept for it can be deleted. Only here can its mail be forgotten.
///
/// Dropping it lets work start again. An account whose mail was not forgotten goes on as before.
#[must_use = "dropping it lets the account's work start again"]
pub struct SuspendedAccount {
    account_id: AccountId,
    engine: Engine,
    is_forgotten: AtomicBool,
    /// Taken only when this is dropped.
    suspension: Option<Arc<Suspension>>,
}

impl Engine {
    /// Stops all of an account's work, its loop included, and waits until it has ended.
    pub async fn suspend_account(&self, account_id: &AccountId) -> SuspendedAccount {
        let suspension = self.0.supervisor.suspend(account_id).await;

        SuspendedAccount {
            account_id: account_id.clone(),
            engine: self.clone(),
            is_forgotten: AtomicBool::new(false),
            suspension: Some(Arc::new(suspension)),
        }
    }
}

impl SuspendedAccount {
    /// Closes the account's connections and deletes everything cached for it. Delete the account's
    /// own row first: whatever is left of its mail after a failure or a crash then belongs to no
    /// account and is shown nowhere.
    ///
    /// It finishes even if the returned future is dropped, with the account suspended until then.
    pub async fn forget_mail(&self) -> Result<(), EngineError> {
        self.is_forgotten.store(true, Ordering::Relaxed);
        let (engine, account_id) = (self.engine.clone(), self.account_id.clone());
        let suspension = self.suspension.clone();

        self.engine
            .0
            .runtime
            .spawn(async move {
                let _suspension = suspension;

                engine.forget_mail(&account_id).await
            })
            .await
            .map_err(|_| EngineError::MailNotRemoved)?
    }
}

impl Engine {
    async fn forget_mail(&self, account_id: &AccountId) -> Result<(), EngineError> {
        self.0
            .accounts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(account_id);
        self.forget_progress(account_id);
        self.0.sessions.close_account(account_id).await;
        self.0
            .store
            .clear_account(account_id)
            .await
            .map_err(|_| EngineError::MailNotRemoved)?;
        // A suggestion that read the rows just before they went may have kept them.
        self.0.correspondents.forget(account_id);
        self.refresh_unread_badge().await;
        // They went with the account.
        self.send(KisaEvent::MailChangesWaiting {
            account_id: account_id.clone(),
            changes: Vec::new(),
        });

        Ok(())
    }
}

impl Drop for SuspendedAccount {
    fn drop(&mut self) {
        self.suspension = None;

        // Disconnecting failed before the account's mail was touched.
        if !self.is_forgotten.load(Ordering::Relaxed)
            && !self.engine.0.supervisor.is_suspended(&self.account_id)
        {
            self.engine.start_worker(&self.account_id);
        }
    }
}
