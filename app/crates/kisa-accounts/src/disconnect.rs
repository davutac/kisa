use std::sync::Arc;

use kisa_contracts::{Account, AccountId, Reply, fallback};
use kisa_db::Lane;
use kisa_mail::Fut;
use kisa_store::trusted_senders::forget_trusted_image_senders;

use crate::accounts::{Accounts, store_failure};
use crate::rows;

/// Holds an account's work still. Dropping it lets work for that address start again.
pub type WorkSuspension = Box<dyn Send>;

/// What the rest of the app does and keeps for an account: the mail engine, sending and drafts.
/// Accounts are connected and disconnected here, and this is how those hear of it.
pub trait AccountOwners: Send + Sync {
    /// The account was added or signed in to again: starts its mail, or tries again if its last
    /// sign-in was refused. Must not wait for that work.
    fn connected(&self, account_id: &AccountId);

    /// Cancels everything running for the account, categorization included, lets nothing new
    /// start, and answers once no writer is left.
    fn suspend<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, WorkSuspension>;

    /// Deletes the account's cached mail, search index and index progress, and what is held of
    /// them in memory.
    fn forget_mail<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>>;

    /// Deletes its scheduled mail, with the attachment files kept for it.
    fn forget_scheduled_mail<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>>;

    /// Deletes its drafts, with the attachment files kept for them.
    fn forget_drafts<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>>;
}

impl Accounts {
    /// Removes an account and everything Kisa keeps for it. Nothing is revoked remotely: the user
    /// revokes the app password, or Kisa's access to a Microsoft account, with their provider.
    ///
    /// Must be called on the runtime. It runs to the end even if the caller stops waiting, so that
    /// leaving halfway cannot leave mail behind.
    pub async fn disconnect(self: &Arc<Self>, account_id: AccountId) -> Reply<Vec<Account>> {
        let accounts = Arc::clone(self);

        tokio::spawn(async move { accounts.remove(&account_id).await })
            .await
            .unwrap_or_else(|_| Err(fallback::DISCONNECT_ACCOUNT.into()))
    }

    async fn remove(&self, account_id: &AccountId) -> Reply<Vec<Account>> {
        let parts = &self.parts;
        let _change = self.changes.lock().await;
        // A writer that is still running could otherwise write mail back after it was deleted.
        let _suspension = parts.owners.suspend(account_id).await;

        // The sign-in goes first: whatever fails after this, nothing connects as the account.
        self.delete_row(account_id).await?;
        parts.sign_ins.forget(account_id);

        // Each is tried even when one before it failed, to leave as little behind as possible.
        let outcomes = [
            parts.owners.forget_mail(account_id).await,
            parts.owners.forget_scheduled_mail(account_id).await,
            parts.settings.forget_account(account_id).await,
            parts.owners.forget_drafts(account_id).await,
            forget_trusted_image_senders(&parts.db, account_id)
                .await
                .map_err(store_failure),
            // Templates can name a signature or account that is gone now.
            parts.templates.announce_all().await,
            // What they showed of the account's mail went with it.
            parts.writing_styles.announce().await,
        ];
        // The account is gone whatever became of its data, and no window may go on showing it.
        let accounts = self.list().await;
        self.announce(accounts.clone());
        outcomes.into_iter().collect::<Reply<()>>()?;

        accounts
    }

    async fn delete_row(&self, account_id: &AccountId) -> Reply<()> {
        let account_id = account_id.clone();

        self.parts
            .db
            .write(
                Lane::Foreground,
                "Could not remove the account",
                move |transaction, _| rows::delete(transaction, &account_id),
            )
            .await
            .map_err(store_failure)
    }
}
