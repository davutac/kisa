//! Signing in to an account's servers before anything about it is stored.

use std::sync::Arc;

use kisa_contracts::{AccountId, DisplayName, SignInMethod};
use kisa_mail::MailError;
use kisa_mail::session::{ImapAuth, ImapConnectRequest, ImapConnector};
use kisa_mail::smtp::{SmtpSignIn, SmtpSignInRequest};
use kisa_mail::store::{DialectKind, MailAccount};
use kisa_text::whitespace::trim;

use crate::sign_ins::AccessToken;

/// Gmail's IMAP extensions, which only Google's servers advertise.
const GMAIL_CAPABILITY: &str = "X-GM-EXT-1";

/// A sign-in the servers accepted, ready to be stored.
pub(crate) struct VerifiedSignIn {
    pub(crate) account: MailAccount,
    pub(crate) display_name: Option<String>,
    /// Sealed, the only form that is stored.
    pub(crate) credentials: Vec<u8>,
    pub(crate) method: SignInMethod,
    /// The access token the servers have just accepted, for the first connection.
    pub(crate) access_token: Option<AccessToken>,
    /// Whether this is for an account that must be connected already, and is not added.
    pub(crate) is_again: bool,
}

/// What an account's IMAP server showed.
pub(crate) struct Incoming {
    /// The server decides it: Gmail's labels and conversation ids are read only where it
    /// advertises them, which also covers Google Workspace domains.
    pub(crate) dialect: DialectKind,
    /// Whether its mail cannot be read from the mailboxes it lists.
    pub(crate) is_hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Incoming,
    Outgoing,
}

/// The ports to real mail servers.
pub(crate) struct MailServersCheck {
    pub(crate) imap: Arc<dyn ImapConnector>,
    pub(crate) smtp: Arc<dyn SmtpSignIn>,
}

impl MailServersCheck {
    /// Signs in over IMAP and lists the mailboxes, as the first sync would.
    pub(crate) async fn incoming(
        &self,
        account: &MailAccount,
        auth: &ImapAuth,
    ) -> Result<Incoming, MailError> {
        let mut session = self
            .imap
            .connect(ImapConnectRequest {
                account_id: account.account_id.clone(),
                auth: auth.clone(),
                server: account.imap.clone(),
            })
            .await?;
        let dialect = if session.capabilities().contains(GMAIL_CAPABILITY) {
            DialectKind::Gmail
        } else {
            DialectKind::Generic
        };
        let mailboxes = session.list_mailboxes().await;
        session.close().await;

        Ok(Incoming {
            dialect,
            is_hidden: dialect.unreadable(&mailboxes?).is_some(),
        })
    }

    /// Signs in over SMTP and quits; nothing is sent.
    pub(crate) async fn outgoing(
        &self,
        account: &MailAccount,
        auth: &ImapAuth,
    ) -> Result<(), MailError> {
        self.smtp
            .verify(SmtpSignInRequest {
                account_id: account.account_id.clone(),
                auth: auth.clone(),
                server: account.smtp.clone(),
            })
            .await
    }
}

/// The account a typed address is, whatever case it was typed in.
pub(crate) fn account_id_of(address: &str) -> Option<AccountId> {
    AccountId::new(address.to_lowercase()).ok()
}

/// The sender name as it is stored; a blank one is none.
pub(crate) fn stored_name(name: Option<&DisplayName>) -> Option<String> {
    name.map(|name| trim(name.as_str()))
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}
