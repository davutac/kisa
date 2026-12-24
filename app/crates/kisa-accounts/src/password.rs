//! Accounts that sign in with an app password.
//!
//! Dropping any of these futures stops the check; nothing is stored here.

use kisa_contracts::{
    AccountId, AccountProvider, PasswordAccountSetup, Reply, SignInMethod, UserError,
};
use kisa_mail::MailError;
use kisa_mail::session::ImapAuth;
use kisa_mail::store::{DialectKind, MailAccount};
use kisa_secrets::SignIn;
use kisa_shared::mail_servers::{
    MailPreset, is_google_mail_host, is_microsoft_consumer_address, is_microsoft_mail_host,
    shown_provider,
};
use kisa_text::whitespace::is_space;
use secrecy::{ExposeSecret, SecretString};

use crate::accounts::Accounts;
use crate::messages::{self, password as text};
use crate::verify::{Incoming, MailServersCheck, Side, VerifiedSignIn, account_id_of, stored_name};

/// Checks a new account: its address is not connected yet, both of its servers accept the
/// sign-in, its mail can be read, and the password can be sealed.
pub(crate) async fn verify_new(
    accounts: &Accounts,
    servers: &MailServersCheck,
    setup: PasswordAccountSetup,
) -> Reply<VerifiedSignIn> {
    setup.validate().map_err(|_| text::INVALID_REQUEST)?;
    let mut account = plan(&setup)?;

    if accounts.find(&account.account_id).await?.is_some() {
        return Err(text::ALREADY_CONNECTED.into());
    }

    let password = sign_in_password(&account, setup.password.expose());
    let auth = password_auth(&account, &password);
    let incoming = check_incoming(servers, &account, &auth).await?;

    // Connected like this, the account would sync Spam and Trash alone and report itself
    // complete, with none of its mail.
    if incoming.is_hidden {
        return Err(messages::gmail_all_mail_hidden());
    }

    check_outgoing(servers, &account, &auth).await?;
    account.dialect = incoming.dialect;
    // A Workspace domain set up by hand is still Gmail.
    if incoming.dialect == DialectKind::Gmail {
        account.provider = AccountProvider::Gmail;
    }

    Ok(VerifiedSignIn {
        credentials: accounts
            .sign_ins()
            .seal(&account.account_id, &SignIn::Password(password))?,
        display_name: stored_name(setup.name.as_ref()),
        account,
        method: SignInMethod::Password,
        access_token: None,
        is_again: false,
    })
}

/// Checks a new app password for a connected account. Its stored servers, user name and provider
/// are used, never any the window sent: only the password changes, so the cached mail stays the
/// mail of the same mailbox.
pub(crate) async fn verify_again(
    accounts: &Accounts,
    servers: &MailServersCheck,
    account_id: &AccountId,
    setup: PasswordAccountSetup,
) -> Reply<VerifiedSignIn> {
    setup.validate().map_err(|_| text::INVALID_REQUEST)?;
    if account_id_of(&setup.email).as_ref() != Some(account_id) {
        return Err(messages::setup::SIGN_IN_ELSEWHERE.into());
    }

    let account = accounts
        .find(account_id)
        .await?
        .ok_or(messages::NOT_CONNECTED)?;
    if account.provider == AccountProvider::Outlook {
        return Err(text::USES_MICROSOFT.into());
    }

    let password = sign_in_password(&account, setup.password.expose());
    let auth = password_auth(&account, &password);

    // Hidden mail does not stand in the way of a new password: the account then says in Settings
    // what to change, with one thing wrong, not two.
    let incoming = check_incoming(servers, &account, &auth).await?;
    check_outgoing(servers, &account, &auth).await?;

    // The cache was built for the other kind of server.
    if incoming.dialect != account.dialect {
        return Err(text::SERVER_CHANGED.into());
    }

    Ok(VerifiedSignIn {
        credentials: accounts
            .sign_ins()
            .seal(account_id, &SignIn::Password(password))?,
        account,
        display_name: None,
        method: SignInMethod::Password,
        access_token: None,
        is_again: true,
    })
}

/// The account a request describes. A provider Kisa knows decides its own servers.
fn plan(setup: &PasswordAccountSetup) -> Reply<MailAccount> {
    let account_id = account_id_of(&setup.email).ok_or(text::INVALID_REQUEST)?;
    let email = account_id.as_str().to_owned();
    let preset = MailPreset::for_address(&email);
    let servers = match (preset, &setup.servers) {
        (Some(preset), _) => preset.servers(),
        (None, Some(servers)) => servers.clone(),
        // Microsoft's servers refuse every password, so asking for server settings would only
        // lead to a sign-in that cannot work.
        (None, None) if is_microsoft_consumer_address(&email) => {
            return Err(text::MICROSOFT.into());
        }
        (None, None) => return Err(text::SERVERS_REQUIRED.into()),
    };

    if is_microsoft_mail_host(&servers.imap.host) {
        return Err(text::MICROSOFT.into());
    }

    Ok(MailAccount {
        account_id,
        // Until the server has said.
        dialect: DialectKind::Generic,
        email,
        imap: servers.imap,
        provider: preset.map_or(AccountProvider::Imap, MailPreset::provider),
        smtp: servers.smtp,
        // As typed, which servers may compare exactly.
        username: setup.email.clone(),
    })
}

/// Google shows an app password in groups of four letters. The spaces are only for reading, so
/// they are dropped before Google's servers see it.
fn sign_in_password(account: &MailAccount, typed: &str) -> SecretString {
    if !is_google_mail_host(&account.imap.host) {
        return SecretString::from(typed);
    }

    // Never grows, which would leave a copy behind.
    let mut password = String::with_capacity(typed.len());
    password.extend(typed.chars().filter(|character| !is_space(*character)));

    SecretString::from(password)
}

fn password_auth(account: &MailAccount, password: &SecretString) -> ImapAuth {
    ImapAuth::Password {
        user: account.username.clone(),
        password: SecretString::from(password.expose_secret()),
    }
}

async fn check_incoming(
    servers: &MailServersCheck,
    account: &MailAccount,
    auth: &ImapAuth,
) -> Reply<Incoming> {
    servers
        .incoming(account, auth)
        .await
        .map_err(|error| explain(account, Side::Incoming, &error))
}

async fn check_outgoing(
    servers: &MailServersCheck,
    account: &MailAccount,
    auth: &ImapAuth,
) -> Reply<()> {
    servers
        .outgoing(account, auth)
        .await
        .map_err(|error| explain(account, Side::Outgoing, &error))
}

/// Says what went wrong in words the user can act on, never the server's. A custom domain on
/// Google's or Apple's servers gets that provider's words.
fn explain(account: &MailAccount, side: Side, error: &MailError) -> UserError {
    let (refused, unreachable, unexpected) =
        match (shown_provider(account.provider, &account.imap.host), side) {
            (AccountProvider::Gmail, _) => (
                text::GMAIL_REFUSED,
                text::GMAIL_UNREACHABLE,
                text::GMAIL_UNEXPECTED,
            ),
            (AccountProvider::Icloud, _) => (
                text::ICLOUD_REFUSED,
                text::ICLOUD_UNREACHABLE,
                text::ICLOUD_UNEXPECTED,
            ),
            (_, Side::Incoming) => (
                text::REFUSED,
                text::INCOMING_UNREACHABLE,
                text::INCOMING_UNEXPECTED,
            ),
            (_, Side::Outgoing) => (
                text::REFUSED,
                text::OUTGOING_UNREACHABLE,
                text::OUTGOING_UNEXPECTED,
            ),
        };

    match error {
        MailError::Auth { .. } => refused,
        MailError::Connection { .. } => unreachable,
        MailError::Throttled { .. } => text::THROTTLED,
        _ => unexpected,
    }
    .into()
}
