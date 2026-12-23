//! Accounts that sign in with Microsoft: the browser sign-in, then the mailbox itself.

use kisa_contracts::{
    AccountId, AccountProvider, MicrosoftAccountSetup, Reply, ShellPort, SignInMethod, UserError,
};
use kisa_mail::MailError;
use kisa_mail::session::ImapAuth;
use kisa_mail::store::{DialectKind, MailAccount};
use kisa_secrets::SignIn;
use kisa_shared::mail_servers::microsoft_servers;

use super::oauth::{MicrosoftSignInError, MicrosoftTokens};
use crate::accounts::Accounts;
use crate::messages::{self, microsoft as text};
use crate::verify::{MailServersCheck, Side, VerifiedSignIn, account_id_of, stored_name};

/// Signs the user in to Microsoft in the system browser, then checks that the mailbox opens over
/// IMAP and that SMTP accepts the same sign-in. `again` is the account the window was opened to
/// sign in to again, if any. An address already connected through Microsoft may sign in again
/// either way, which keeps its cached mail; one connected with a password may not.
///
/// Dropping the future stops it at any point and closes the browser sign-in's listener; nothing
/// is stored here.
pub(crate) async fn verify(
    accounts: &Accounts,
    servers: &MailServersCheck,
    shell: &dyn ShellPort,
    again: Option<&AccountId>,
    setup: MicrosoftAccountSetup,
) -> Reply<VerifiedSignIn> {
    setup.validate().map_err(|_| text::INVALID_REQUEST)?;
    let account_id = account_id_of(&setup.email).ok_or(text::INVALID_REQUEST)?;
    if again.is_some_and(|again| *again != account_id) {
        return Err(messages::setup::SIGN_IN_ELSEWHERE.into());
    }

    let oauth = accounts.sign_ins().microsoft().ok_or(text::UNAVAILABLE)?;

    match accounts.find(&account_id).await? {
        Some(existing) if existing.provider != AccountProvider::Outlook => {
            return Err(text::ALREADY_CONNECTED.into());
        }
        None if again.is_some() => return Err(messages::NOT_CONNECTED.into()),
        _ => {}
    }

    let tokens = oauth
        .sign_in(shell, &setup.email)
        .await
        .map_err(explain_sign_in)?;
    let refresh_token = tokens.refresh_token.clone().ok_or(text::NOT_KEPT)?;

    let email = account_id.as_str().to_owned();
    let mail_servers = microsoft_servers(&email);
    let mut account = MailAccount {
        account_id,
        // Until the server has said.
        dialect: DialectKind::Generic,
        email,
        imap: mail_servers.imap,
        provider: AccountProvider::Outlook,
        smtp: mail_servers.smtp,
        // As typed: XOAUTH2 names it as the mailbox to open.
        username: setup.email,
    };
    let auth = ImapAuth::OAuth {
        user: account.username.clone(),
        access_token: tokens.access_token.clone(),
        expires_at: tokens.expires_at,
    };

    let incoming = servers
        .incoming(&account, &auth)
        .await
        .map_err(|error| explain_mailbox(&account, &tokens, Side::Incoming, &error))?;
    servers
        .outgoing(&account, &auth)
        .await
        .map_err(|error| explain_mailbox(&account, &tokens, Side::Outgoing, &error))?;
    account.dialect = incoming.dialect;

    Ok(VerifiedSignIn {
        credentials: accounts.sign_ins().seal(
            &account.account_id,
            &SignIn::MicrosoftOauth { refresh_token },
        )?,
        display_name: stored_name(setup.name.as_ref()),
        account,
        method: SignInMethod::Microsoft,
        access_token: Some(tokens.into()),
        is_again: again.is_some(),
    })
}

fn explain_sign_in(error: MicrosoftSignInError) -> UserError {
    match error {
        MicrosoftSignInError::Cancelled => text::CANCELLED,
        MicrosoftSignInError::Local => text::START_FAILED,
        MicrosoftSignInError::Refused => text::REFUSED,
        MicrosoftSignInError::Timeout => text::TIMEOUT,
        MicrosoftSignInError::Unavailable => text::UNREACHABLE,
    }
    .into()
}

/// A mailbox that refuses a token Microsoft has just issued either has IMAP turned off, the
/// default for a new Outlook.com account, or belongs to another account than the one the browser
/// signed in, which only the sign-in's own answer can tell apart.
fn explain_mailbox(
    account: &MailAccount,
    tokens: &MicrosoftTokens,
    side: Side,
    error: &MailError,
) -> UserError {
    let is_other_account = tokens
        .signed_in_as
        .as_ref()
        .is_some_and(|address| address.to_lowercase() != account.email);

    match (error, side) {
        (MailError::Auth { .. }, _) if is_other_account => text::DIFFERENT_ACCOUNT,
        (MailError::Auth { .. }, Side::Incoming) => text::MAILBOX_REFUSED,
        (MailError::Auth { .. }, Side::Outgoing) => text::SENDING_REFUSED,
        (MailError::Connection { .. }, _) => text::UNREACHABLE,
        (MailError::Throttled { .. }, _) => text::THROTTLED,
        _ => text::UNEXPECTED,
    }
    .into()
}
