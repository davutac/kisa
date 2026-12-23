//! One signed-in connection, as the mail engine uses it.
//!
//! Every call names its mailbox, and the session selects it when it is not selected already.
//! What a server does on its own is dealt with in [`crate::connection`]; the calls themselves
//! are in [`mailboxes`], [`messages`] and [`watch`].

mod mailboxes;
mod messages;
mod watch;

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kisa_contracts::EpochMs;
use kisa_mail::Fut;
use kisa_mail::errors::MailError;
use kisa_mail::ids::{AccountId, ModSeq, Uid, UidValidity};
use kisa_mail::session::{
    FetchFields, FetchedMessage, ImapMailbox, ImapSession, MailboxSearch, MailboxState,
    StoreOperation, UidSelection, WatchOptions, WatchOutcome,
};

use crate::connection::Connection;
use crate::failure::Failure;
use crate::limits;
use crate::namespace::Namespace;

pub(crate) struct Session {
    account_id: AccountId,
    connection: Connection,
    namespace: Namespace,
    /// When the access token it signed in with stops working.
    expires_at: Option<EpochMs>,
}

impl Session {
    pub fn new(
        account_id: AccountId,
        connection: Connection,
        namespace: Namespace,
        expires_at: Option<EpochMs>,
    ) -> Self {
        Self {
            account_id,
            connection,
            namespace,
            expires_at,
        }
    }

    /// How long until the access token expires. Read from the wall clock each time: other
    /// clocks stand still while the computer sleeps.
    fn remaining(&self) -> Option<Duration> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let expiry = Duration::from_millis(u64::try_from(self.expires_at?).unwrap_or(0));

        Some(expiry.saturating_sub(now))
    }

    /// The connection, unless its token is about to expire: a server ends the session at the
    /// first command after that, and whether it carried that command out is anyone's guess.
    fn connection(&mut self) -> Result<&mut Connection, Failure> {
        if self
            .remaining()
            .is_some_and(|remaining| remaining <= limits::EXPIRY_CUTOFF)
        {
            self.connection.close();
        }

        if self.connection.is_usable() {
            Ok(&mut self.connection)
        } else {
            Err(Failure::Lost)
        }
    }
}

/// Turns the failure of a call about `path` into the engine's error.
fn finish<'a, T: 'a>(
    account_id: AccountId,
    path: Option<&'a str>,
    call: impl Future<Output = Result<T, Failure>> + Send + 'a,
) -> Fut<'a, Result<T, MailError>> {
    Box::pin(async move {
        call.await
            .map_err(|failure| failure.into_mail_error(&account_id, path))
    })
}

impl ImapSession for Session {
    fn capabilities(&self) -> &HashSet<String> {
        self.connection.capabilities()
    }

    /// False from [`limits::EXPIRY_LEAD`] before the token expires too, so that whoever keeps
    /// sessions replaces this one between two pieces of work and not in the middle of one.
    fn is_usable(&self) -> bool {
        self.connection.is_usable()
            && self
                .remaining()
                .is_none_or(|remaining| remaining > limits::EXPIRY_LEAD)
    }

    fn append<'a>(
        &'a mut self,
        path: &'a str,
        message: &'a [u8],
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.append_message(path, message, flags),
        )
    }

    fn copy<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.copy_messages(path, uid_validity, uids, destination),
        )
    }

    fn create_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>> {
        finish(self.account_id.clone(), Some(path), self.create(path))
    }

    fn delete_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>> {
        finish(self.account_id.clone(), Some(path), self.delete(path))
    }

    fn expunge<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.expunge_messages(path, uid_validity, uids),
        )
    }

    fn fetch<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        selection: &'a UidSelection,
        fields: &'a FetchFields,
        changed_since: Option<ModSeq>,
    ) -> Fut<'a, Result<Vec<FetchedMessage>, MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.fetch_messages(path, uid_validity, selection, fields, changed_since),
        )
    }

    fn fetch_section<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uid: Uid,
        section: &'a str,
        max_bytes: u64,
    ) -> Fut<'a, Result<Option<Vec<u8>>, MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.fetch_one_section(path, uid_validity, uid, section, max_bytes),
        )
    }

    fn has_message<'a>(
        &'a mut self,
        path: &'a str,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<bool, MailError>> {
        finish(self.account_id.clone(), Some(path), async move {
            let found = self.search_messages(path, None, search).await?;
            Ok(!found.is_empty())
        })
    }

    fn list_mailboxes(&mut self) -> Fut<'_, Result<Vec<ImapMailbox>, MailError>> {
        finish(self.account_id.clone(), None, self.list())
    }

    fn move_messages<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.move_to(path, uid_validity, uids, destination),
        )
    }

    fn rename_mailbox<'a>(
        &'a mut self,
        path: &'a str,
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.rename(path, destination),
        )
    }

    fn search<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<Vec<Uid>, MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.search_messages(path, Some(uid_validity), search),
        )
    }

    fn set_gmail_labels<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        labels: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.store_labels(path, uid_validity, uids, operation, labels),
        )
    }

    fn set_flags<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.store_flags(path, uid_validity, uids, operation, flags),
        )
    }

    fn status<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<MailboxState, MailError>> {
        finish(self.account_id.clone(), Some(path), self.read_status(path))
    }

    fn watch<'a>(
        &'a mut self,
        path: &'a str,
        options: WatchOptions,
    ) -> Fut<'a, Result<WatchOutcome, MailError>> {
        finish(
            self.account_id.clone(),
            Some(path),
            self.watch_mailbox(path, options),
        )
    }

    fn close(self: Box<Self>) -> Fut<'static, ()> {
        Box::pin(self.connection.leave(limits::LOGOUT))
    }
}
