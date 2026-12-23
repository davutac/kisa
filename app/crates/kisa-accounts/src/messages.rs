//! Every failure the Add account window can show. A server's reply can echo the address or the
//! command that carried the password, so none of it is ever part of one.

use kisa_contracts::UserError;
use kisa_mail::dialects::GMAIL_ALL_MAIL_HIDDEN;

pub(crate) const NOT_CONNECTED: &str = "This account is no longer connected.";
pub(crate) const SAVE_FAILED: &str = "Could not save the account.";
/// A sign-in that could not be sealed.
pub(crate) const SEAL_FAILED: &str = "Secure credential storage failed";

pub(crate) mod password {
    pub(crate) const ALREADY_CONNECTED: &str = "This account is already connected.";
    pub(crate) const GMAIL_REFUSED: &str =
        "Gmail refused the password. Use an app password, not your Google Account password.";
    pub(crate) const GMAIL_UNEXPECTED: &str = "Gmail did not respond as expected. Try again later.";
    pub(crate) const GMAIL_UNREACHABLE: &str =
        "Could not reach Gmail. Check your connection and try again.";
    pub(crate) const ICLOUD_REFUSED: &str = "iCloud refused the password. Use an app-specific password, not your Apple Account password.";
    pub(crate) const ICLOUD_UNEXPECTED: &str =
        "iCloud Mail did not respond as expected. Try again later.";
    pub(crate) const ICLOUD_UNREACHABLE: &str =
        "Could not reach iCloud Mail. Check your connection and try again.";
    pub(crate) const INCOMING_UNEXPECTED: &str =
        "The incoming mail server did not respond as expected. Check its settings.";
    pub(crate) const INCOMING_UNREACHABLE: &str =
        "Could not reach the incoming mail server. Check its settings and your connection.";
    pub(crate) const INVALID_REQUEST: &str =
        "Check the email address, password and server settings.";
    pub(crate) const MICROSOFT: &str =
        "Outlook and Microsoft 365 accounts sign in with Microsoft, not a password.";
    pub(crate) const OUTGOING_UNEXPECTED: &str =
        "The outgoing mail server did not respond as expected. Check its settings.";
    pub(crate) const OUTGOING_UNREACHABLE: &str =
        "Could not reach the outgoing mail server. Check its settings and your connection.";
    pub(crate) const REFUSED: &str = "The mail server refused the email address or password.";
    pub(crate) const SERVER_CHANGED: &str = "The mail server no longer answers as it did when this account was added. Disconnect the account and add it again.";
    pub(crate) const SERVERS_REQUIRED: &str = "Enter the incoming and outgoing server settings.";
    pub(crate) const THROTTLED: &str = "The mail server is busy. Try again in a few minutes.";
    pub(crate) const USES_MICROSOFT: &str = "This account signs in with Microsoft.";
}

pub(crate) mod microsoft {
    pub(crate) const ALREADY_CONNECTED: &str = "This address is already connected with a password.";
    pub(crate) const CANCELLED: &str = "Microsoft sign-in was cancelled.";
    pub(crate) const DIFFERENT_ACCOUNT: &str = "Microsoft signed in a different account than the address you entered. Try again and choose that account.";
    pub(crate) const INVALID_REQUEST: &str = "Check the email address.";
    pub(crate) const MAILBOX_REFUSED: &str = "Outlook would not open this mailbox. Turn on IMAP in Outlook.com under Settings, Mail, Forwarding and IMAP, then try again.";
    pub(crate) const NOT_KEPT: &str = "Microsoft did not let Kisa stay signed in. Try again.";
    pub(crate) const REFUSED: &str = "Microsoft did not allow the sign-in. Try again.";
    pub(crate) const SENDING_REFUSED: &str = "Outlook lets Kisa read this mailbox but not send from it. A work or school account may have sending from mail apps turned off.";
    pub(crate) const START_FAILED: &str = "Could not start Microsoft sign-in. Try again.";
    pub(crate) const THROTTLED: &str = "Outlook is busy. Try again in a few minutes.";
    pub(crate) const TIMEOUT: &str = "Microsoft sign-in was not finished in time. Try again.";
    pub(crate) const UNAVAILABLE: &str = "This build of Kisa can't sign in to Microsoft accounts.";
    pub(crate) const UNEXPECTED: &str =
        "Outlook's mail servers did not respond as expected. Try again later.";
    pub(crate) const UNREACHABLE: &str =
        "Could not reach Microsoft. Check your connection and try again.";
    pub(crate) const USES_PASSWORD: &str = "This account signs in with a password.";
}

pub(crate) mod setup {
    pub(crate) const ALREADY_SIGNING_IN: &str = "Already signing in";
    pub(crate) const CLOSED: &str = "Account setup was closed";
    pub(crate) const NOT_OPEN: &str = "Account setup is no longer open";
    pub(crate) const SIGN_IN_ELSEWHERE: &str = "This window signs in to another account.";
}

pub(crate) fn gmail_all_mail_hidden() -> UserError {
    UserError::new(format!("{GMAIL_ALL_MAIL_HIDDEN} Then try again."))
}
