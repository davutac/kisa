//! What the engine asks of the rest of the app.

use kisa_contracts::{SenderBrand, ThreadId, ThreadListChange};
use kisa_mail::ids::AccountId;
use kisa_mail::session::ImapAuth;
use kisa_mail::store::{MailAccount, MessageHeader};
use kisa_mail::{Fut, MailError};
use kisa_store::reads::NotificationMessage;

use crate::Engine;

/// What accounts sign in with.
pub trait SignIns: Send + Sync {
    /// An account's sign-in, ready to use. For OAuth that is an access token, renewed first when
    /// it is about to run out.
    ///
    /// [`MailError::Auth`] means only the user can help, by signing in again. A credential store
    /// or a sign-in service that cannot be reached is [`MailError::Connection`], which is retried.
    fn resolve<'a>(&'a self, account: &'a MailAccount) -> Fut<'a, Result<ImapAuth, MailError>>;

    /// A server refused `sign_in`, which [`resolve`](Self::resolve) gave. An access token is not
    /// to be given again: the next call renews it, unless another connection already has.
    fn refused<'a>(&'a self, account_id: &'a AccountId, sign_in: &'a ImapAuth) -> Fut<'a, ()>;
}

/// The operating system's notifications of new mail. Their buttons act through the engine they are
/// shown for.
pub trait Notifier: Send + Sync {
    /// Whether anything can be shown. New mail's text is not fetched early otherwise.
    fn is_supported(&self) -> bool;

    /// Shows one for each message. A failure is the notifier's own to handle.
    fn show<'a>(&'a self, engine: &'a Engine, messages: Vec<NotificationMessage>) -> Fut<'a, ()>;

    /// Called with every change to the lists, before the UI hears of it, to take down the
    /// notifications of conversations that are read or have left the Inbox. Must not block.
    fn lists_changed(&self, changes: &[ThreadListChange]);
}

/// The logos domains publish for the mail they send.
pub trait SenderBrands: Send + Sync {
    /// `None` when there is none, or it could not be had.
    fn find<'a>(&'a self, sender: BrandQuery<'a>) -> Fut<'a, Option<SenderBrand>>;
}

#[derive(Clone, Copy)]
pub struct BrandQuery<'a> {
    pub from_address: &'a str,
    pub headers: &'a [MessageHeader],
    /// Whether the sender's own servers may be contacted, which tells them the mail was opened.
    /// Otherwise only a logo already kept is given.
    pub allow_discovery: bool,
}

/// Labels new conversations for the user, where they asked for that.
pub trait Categorizer: Send + Sync {
    fn is_enabled<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, bool>;

    /// Conversations new to the Inbox. Must not block.
    fn new_threads(&self, account_id: &AccountId, thread_ids: Vec<ThreadId>);
}
