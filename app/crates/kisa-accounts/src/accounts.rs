use std::collections::HashSet;
use std::sync::Arc;

use kisa_contracts::{
    Account, AccountId, AccountProvider, DisplayName, EventSink, KisaEvent, Reply, Sealer,
    SignInMethod, UserError, fallback,
};
use kisa_db::{Db, Lane, StoreError};
use kisa_mail::store::MailAccount;
use kisa_secrets::SignIn;
use kisa_settings::{AccountSettingsService, TemplateService, WritingStyleService};
use secrecy::SecretString;
use tokio::sync::Mutex;

use crate::disconnect::AccountOwners;
use crate::messages;
use crate::rows;
use crate::sign_ins::AccountSignIns;
use crate::verify::{VerifiedSignIn, stored_name};

pub struct AccountsParts {
    pub db: Db,
    pub events: Arc<dyn EventSink>,
    pub owners: Arc<dyn AccountOwners>,
    pub settings: Arc<AccountSettingsService>,
    pub sign_ins: Arc<AccountSignIns>,
    pub templates: Arc<TemplateService>,
    pub writing_styles: Arc<WritingStyleService>,
}

/// The connected accounts.
pub struct Accounts {
    pub(crate) parts: AccountsParts,
    /// Held by each change until every window has been told of it. Lists then arrive in the order
    /// they were true, and an address cannot be added again while its old mail is being deleted.
    pub(crate) changes: Mutex<()>,
}

impl Accounts {
    pub fn new(parts: AccountsParts) -> Self {
        Self {
            parts,
            changes: Mutex::default(),
        }
    }

    /// Every connected account in the user's order.
    pub async fn list(&self) -> Reply<Vec<Account>> {
        self.parts
            .db
            .read(fallback::LIST_ACCOUNTS, rows::list)
            .await
            .map_err(store_failure)
    }

    /// Saves the user's order. The list must name every connected account exactly once, so one
    /// that raced a connect or disconnect is refused.
    pub async fn reorder(&self, order: Vec<AccountId>) -> Reply<()> {
        let _change = self.changes.lock().await;
        let is_complete = self
            .parts
            .db
            .write(
                Lane::Foreground,
                fallback::REORDER_ACCOUNTS,
                move |transaction, _| {
                    let connected: HashSet<AccountId> = rows::list(transaction)?
                        .into_iter()
                        .map(|account| account.account_id)
                        .collect();
                    let named: HashSet<AccountId> = order.iter().cloned().collect();

                    if order.len() != connected.len() || named != connected {
                        return Ok(false);
                    }
                    for (position, account_id) in order.iter().enumerate() {
                        rows::set_position(transaction, account_id, position)?;
                    }

                    Ok(true)
                },
            )
            .await
            .map_err(store_failure)?;

        if is_complete {
            Ok(())
        } else {
            Err("Account order did not match connected accounts".into())
        }
    }

    /// Sets the sender name an account's mail goes out with, from the next message on. A blank
    /// one clears it.
    pub async fn rename(&self, account_id: AccountId, name: DisplayName) -> Reply<Vec<Account>> {
        let _change = self.changes.lock().await;
        let name = stored_name(Some(&name));
        let is_connected = self
            .parts
            .db
            .write(
                Lane::Foreground,
                fallback::UPDATE_ACCOUNT_NAME,
                move |transaction, now| {
                    rows::rename(transaction, &account_id, name.as_deref(), now)
                },
            )
            .await
            .map_err(store_failure)?;

        if !is_connected {
            return Err("That account is no longer connected".into());
        }

        let accounts = self.list().await?;
        self.announce(Ok(accounts.clone()));

        Ok(accounts)
    }

    pub(crate) fn sign_ins(&self) -> &AccountSignIns {
        &self.parts.sign_ins
    }

    /// The connected account, in the words of the Add account window when that cannot be told.
    pub(crate) async fn find(&self, account_id: &AccountId) -> Reply<Option<MailAccount>> {
        let account_id = account_id.clone();

        self.parts
            .db
            .read(messages::SAVE_FAILED, move |connection| {
                rows::find(connection, &account_id)
            })
            .await
            .map_err(store_failure)
    }

    /// Stores a sign-in its servers accepted, starts the account's mail and tells every window. A
    /// new address is added; for one already connected, only its sign-in is replaced, and only by
    /// one of the same kind. Whether it is connected is looked at in the same transaction, since
    /// the check took a while.
    ///
    /// Run to the end once begun, so that a saved account always starts.
    pub(crate) async fn save(&self, verified: VerifiedSignIn) -> Reply<()> {
        let VerifiedSignIn {
            account,
            display_name,
            credentials,
            method,
            access_token,
            is_again,
        } = verified;
        let account_id = account.account_id.clone();
        let _change = self.changes.lock().await;

        self.parts
            .db
            .write(
                Lane::Foreground,
                messages::SAVE_FAILED,
                move |transaction, now| {
                    let existing = rows::find(transaction, &account.account_id)?.map(|existing| {
                        if existing.provider == AccountProvider::Outlook {
                            SignInMethod::Microsoft
                        } else {
                            SignInMethod::Password
                        }
                    });

                    let refusal = match (existing, method) {
                        (None, _) if is_again => messages::NOT_CONNECTED,
                        (None, _) => {
                            rows::insert(
                                transaction,
                                &account,
                                display_name.as_deref(),
                                &credentials,
                                now,
                            )?;
                            return Ok(Ok(()));
                        }
                        (Some(SignInMethod::Password), SignInMethod::Microsoft) => {
                            messages::microsoft::ALREADY_CONNECTED
                        }
                        (Some(_), SignInMethod::Password) if !is_again => {
                            messages::password::ALREADY_CONNECTED
                        }
                        (Some(SignInMethod::Microsoft), SignInMethod::Password) => {
                            messages::NOT_CONNECTED
                        }
                        (Some(_), _) => {
                            rows::replace_sign_in(
                                transaction,
                                &account.account_id,
                                &credentials,
                                now,
                            )?;
                            return Ok(Ok(()));
                        }
                    };

                    Ok(Err(refusal))
                },
            )
            .await
            .map_err(store_failure)??;

        if let Some(access_token) = access_token {
            self.parts.sign_ins.remember(&account_id, access_token);
        }
        self.parts.owners.connected(&account_id);
        self.announce(self.list().await);

        Ok(())
    }

    pub(crate) fn announce(&self, accounts: Reply<Vec<Account>>) {
        self.parts.events.send(KisaEvent::AccountsChanged(accounts));
    }
}

/// A failed job in the words it was given.
pub(crate) fn store_failure(error: StoreError) -> UserError {
    tracing::warn!(what = error.what, reason = %error.reason, "an account query failed");
    error.what.into()
}

/// Saves an account without asking any server, for demo mode's sample accounts.
pub async fn add_sample_account(
    db: &Db,
    sealer: &dyn Sealer,
    account: MailAccount,
    name: &DisplayName,
    password: SecretString,
) -> Reply<()> {
    const FAILED: &str = "Could not connect the demo accounts";

    let credentials = SignIn::Password(password)
        .seal(sealer, &account.account_id)
        .map_err(|_| FAILED)?;
    let name = stored_name(Some(name));

    db.write(Lane::Foreground, FAILED, move |transaction, now| {
        rows::insert(transaction, &account, name.as_deref(), &credentials, now)
    })
    .await
    .map_err(store_failure)
}
