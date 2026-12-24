use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};

use kisa_contracts::{AccountId, EpochMs, Reply, SealError, Sealer, redacted_debug};
use kisa_db::{Clock, Db, Lane};
use kisa_mail::MailError;
use kisa_mail::session::ImapAuth;
use kisa_secrets::{SignIn, credential_storage_message};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::Mutex;

use crate::messages;
use crate::microsoft::MicrosoftOauth;
use crate::microsoft::oauth::{MicrosoftSignInError, MicrosoftTokens};
use crate::rows;

/// A connection opened with a token about to expire is closed again almost at once, so a token
/// with less than this left is renewed first.
const MIN_REMAINING_MS: EpochMs = 5 * 60_000;

#[derive(Clone)]
pub(crate) struct AccessToken {
    pub(crate) access_token: SecretString,
    pub(crate) expires_at: EpochMs,
}

redacted_debug!(AccessToken { expires_at });

/// An account's access token, if it has one. Locked for as long as a renewal takes, so that
/// connections opened together make one request and share its token.
type Slot = Arc<Mutex<Option<AccessToken>>>;

/// Opens the sign-in of a connected account: its app password, or for a Microsoft account an
/// access token, renewed from its refresh token when it runs low.
///
/// Access tokens are kept here, in memory, and nowhere else.
pub struct AccountSignIns {
    db: Db,
    sealer: Arc<dyn Sealer>,
    microsoft: Option<MicrosoftOauth>,
    clock: Clock,
    /// Forgetting an account, or signing in to it again, takes its slot out of the map, so a
    /// renewal still running for the old sign-in ends in a slot nobody reads.
    slots: StdMutex<HashMap<AccountId, Slot>>,
}

impl AccountSignIns {
    /// `microsoft` is absent in a build without a client ID, which then offers no such sign-in.
    pub fn new(
        db: Db,
        sealer: Arc<dyn Sealer>,
        microsoft: Option<MicrosoftOauth>,
        clock: Clock,
    ) -> Self {
        Self {
            db,
            sealer,
            microsoft,
            clock,
            slots: StdMutex::default(),
        }
    }

    /// The sign-in for a connection about to be made, decrypted only now.
    ///
    /// [`MailError::Auth`] means only the user can help, by signing in again. Microsoft being busy
    /// or unreachable refused nothing, so it is [`MailError::Connection`], tried again later.
    pub async fn resolve(&self, account_id: &AccountId) -> Result<ImapAuth, MailError> {
        let slot = Arc::clone(self.slots().entry(account_id.clone()).or_default());
        // Read after waiting: another connection may have renewed, and rotated, meanwhile.
        let mut kept = slot.lock().await;
        let (user, sealed) = self.stored(account_id).await?;

        let sign_in =
            SignIn::open(&*self.sealer, account_id, &sealed).map_err(|error| match error {
                SealError::Unavailable => {
                    connection(account_id, "Secure credential storage is unavailable")
                }
                SealError::Unreadable => auth(
                    account_id,
                    "Could not read the saved sign-in. Sign in to the account again.",
                ),
            })?;

        let refresh_token = match sign_in {
            SignIn::Password(password) => return Ok(ImapAuth::Password { user, password }),
            SignIn::MicrosoftOauth { refresh_token } => refresh_token,
        };

        let is_usable = |token: &AccessToken| token.expires_at - (self.clock)() > MIN_REMAINING_MS;
        let token = match kept.as_ref().filter(|token| is_usable(token)) {
            Some(token) => token.clone(),
            None => {
                let token = self.renew(account_id, &sealed, &refresh_token).await?;
                *kept = Some(token.clone());
                token
            }
        };

        Ok(ImapAuth::OAuth {
            user,
            access_token: token.access_token,
            expires_at: token.expires_at,
        })
    }

    /// Tells that a server refused this sign-in. An access token can stop working before its
    /// time, so the next [`resolve`](Self::resolve) renews it: only a refused renewal, or a
    /// refused fresh token, is the account itself being turned away. A token renewed by another
    /// connection meanwhile is kept. A refused password is final at once.
    pub async fn refused(&self, account_id: &AccountId, refused: &ImapAuth) {
        let ImapAuth::OAuth { access_token, .. } = refused else {
            return;
        };
        let Some(slot) = self.slots().get(account_id).cloned() else {
            return;
        };

        slot.lock()
            .await
            .take_if(|kept| kept.access_token.expose_secret() == access_token.expose_secret());
    }

    /// Forgets what is kept in memory for an account.
    pub(crate) fn forget(&self, account_id: &AccountId) {
        self.slots().remove(account_id);
    }

    /// Keeps the token a new sign-in brought, which its servers have just accepted.
    pub(crate) fn remember(&self, account_id: &AccountId, token: AccessToken) {
        self.slots()
            .insert(account_id.clone(), Arc::new(Mutex::new(Some(token))));
    }

    pub(crate) fn microsoft(&self) -> Option<&MicrosoftOauth> {
        self.microsoft.as_ref()
    }

    /// The only form a sign-in is stored in.
    pub(crate) fn seal(&self, account_id: &AccountId, sign_in: &SignIn) -> Reply<Vec<u8>> {
        sign_in
            .seal(&*self.sealer, account_id)
            .map_err(|error| match error {
                SealError::Unavailable => credential_storage_message().into(),
                SealError::Unreadable => messages::SEAL_FAILED.into(),
            })
    }

    async fn stored(&self, account_id: &AccountId) -> Result<(String, Vec<u8>), MailError> {
        let wanted = account_id.clone();

        self.db
            .read("Could not load the account's sign-in", move |connection| {
                rows::sign_in(connection, &wanted)
            })
            .await
            .map_err(|error| connection(account_id, error.what))?
            .ok_or_else(|| auth(account_id, "This account is not connected"))
    }

    async fn renew(
        &self,
        account_id: &AccountId,
        sealed: &[u8],
        refresh_token: &SecretString,
    ) -> Result<AccessToken, MailError> {
        let oauth = self.microsoft.as_ref().ok_or_else(|| {
            auth(
                account_id,
                "This build of Kisa can't sign in to Microsoft accounts",
            )
        })?;
        let tokens = oauth
            .renew(refresh_token)
            .await
            .map_err(|error| match error {
                MicrosoftSignInError::Unavailable => {
                    connection(account_id, "Could not reach Microsoft to renew the sign-in")
                }
                _ => auth(
                    account_id,
                    "Sign in to Microsoft again to keep receiving mail",
                ),
            })?;

        if let Some(next) = &tokens.refresh_token
            && next.expose_secret() != refresh_token.expose_secret()
        {
            self.rotate(account_id, sealed, next.clone()).await;
        }

        Ok(tokens.into())
    }

    /// Stores the refresh token Microsoft issued with a renewal in place of the one used. When
    /// that fails the old one stays, which Microsoft still accepts, so the connection being
    /// opened goes ahead.
    async fn rotate(&self, account_id: &AccountId, used: &[u8], refresh_token: SecretString) {
        let is_stored = match self.seal(account_id, &SignIn::MicrosoftOauth { refresh_token }) {
            Err(_) => false,
            Ok(credentials) => {
                let account_id = account_id.clone();
                let used = used.to_owned();

                self.db
                    .write(
                        Lane::Foreground,
                        "Could not store a renewed sign-in",
                        move |transaction, now| {
                            rows::rotate_sign_in(transaction, &account_id, &used, &credentials, now)
                        },
                    )
                    .await
                    .is_ok()
            }
        };

        if !is_stored {
            tracing::warn!("Could not store a renewed Microsoft sign-in");
        }
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<AccountId, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl From<MicrosoftTokens> for AccessToken {
    fn from(tokens: MicrosoftTokens) -> Self {
        Self {
            access_token: tokens.access_token,
            expires_at: tokens.expires_at,
        }
    }
}

fn auth(account_id: &AccountId, message: &str) -> MailError {
    MailError::Auth {
        account_id: account_id.clone(),
        message: message.to_owned(),
    }
}

fn connection(account_id: &AccountId, message: &str) -> MailError {
    MailError::Connection {
        account_id: account_id.clone(),
        message: message.to_owned(),
    }
}
