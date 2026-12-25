//! The mail cache in SQLite: the write side of the engine's [`MailStore`] port.
//!
//! Every write is one job on the database's writing thread, and so one transaction: it changes
//! copies, brings the messages and conversations they belong to up to date
//! ([`projections`](crate::projections)), and saves the sync progress the change covers.

mod batch;
mod bodies;
mod copies;
mod flags;
mod mailboxes;
mod origins;

use std::collections::HashMap;
use std::sync::Arc;

use kisa_contracts::EpochMs;
use kisa_db::{Db, Lane};
use kisa_mail::ids::{AccountId, LabelId, MessageId, ThreadId, Uid};
use kisa_mail::store::{
    BodyCandidate, BodyCandidateQuery, CopyOrigin, LabelRename, LocationChange, MailAccount,
    MailStore, MailboxBatch, MailboxCounts, MailboxProgress, MailboxRecord, MessageBodies,
    StoredAttachment, TakenCopies, ThreadChanges, ThreadLocation, UserLabel,
};
use kisa_mail::{Fut, MailError};
use rusqlite::{Connection, Transaction};

use crate::correspondents::CorrespondentCache;
use crate::sql::to_mail_error;

/// One cache for every account. A copy made with [`on_lane`](Self::on_lane) shares everything with
/// the one it came from; the app makes one for the user's work and one for the background's.
#[derive(Clone)]
pub struct SqliteMailStore {
    db: Db,
    lane: Lane,
    correspondents: Arc<CorrespondentCache>,
    origins: Arc<origins::CopyOrigins>,
}

pub(crate) use copies::of_messages as copies_of_messages;

type Answer<'a, T> = Fut<'a, Result<T, MailError>>;

impl SqliteMailStore {
    /// `correspondents` learns the people in mail as it is saved, and forgets those of an account
    /// that is cleared.
    pub fn new(db: Db, correspondents: Arc<CorrespondentCache>) -> Self {
        Self {
            db,
            lane: Lane::Foreground,
            correspondents,
            origins: Arc::default(),
        }
    }

    /// The same cache, whose writes wait in `lane`.
    pub fn on_lane(&self, lane: Lane) -> Self {
        Self {
            lane,
            ..self.clone()
        }
    }

    fn write<'a, T: Send + 'static>(
        &'a self,
        what: &'static str,
        job: impl FnOnce(&Transaction<'_>, EpochMs) -> rusqlite::Result<T> + Send + 'static,
    ) -> Answer<'a, T> {
        let written = self.db.write(self.lane, what, job);

        Box::pin(async { written.await.map_err(to_mail_error) })
    }

    fn read<'a, T: Send + 'static>(
        &'a self,
        what: &'static str,
        job: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Answer<'a, T> {
        let read = self.db.read(what, job);

        Box::pin(async { read.await.map_err(to_mail_error) })
    }
}

/// A write that has nothing to do.
fn no_changes<'a>() -> Answer<'a, ThreadChanges> {
    Box::pin(std::future::ready(Ok(ThreadChanges::default())))
}

impl MailStore for SqliteMailStore {
    fn apply_location_changes<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        changes: Vec<LocationChange>,
        progress: MailboxProgress,
    ) -> Answer<'a, ThreadChanges> {
        let (account_id, path) = (account_id.clone(), path.to_owned());

        self.write("Could not save mail changes", move |transaction, now| {
            flags::apply_location_changes(transaction, &account_id, &path, changes, &progress, now)
        })
    }

    fn apply_mailbox_batch<'a>(
        &'a self,
        account_id: &'a AccountId,
        batch: MailboxBatch,
    ) -> Answer<'a, ThreadChanges> {
        let batch = Arc::new(batch);
        let saved = {
            let (account_id, batch) = (account_id.clone(), Arc::clone(&batch));

            self.write("Could not save fetched mail", move |transaction, now| {
                batch::apply(transaction, &account_id, &batch, now)
            })
        };

        Box::pin(async move {
            let changes = saved.await?;
            self.correspondents.remember_batch(account_id, &batch);

            Ok(changes)
        })
    }

    fn body_candidates<'a>(
        &'a self,
        account_id: &'a AccountId,
        query: BodyCandidateQuery,
    ) -> Answer<'a, Vec<BodyCandidate>> {
        let account_id = account_id.clone();

        self.read("Could not load pending mail", move |connection| {
            bodies::candidates(connection, &account_id, &query)
        })
    }

    fn clear_account<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, ()> {
        let account_id = account_id.clone();
        let (correspondents, origins) =
            (Arc::clone(&self.correspondents), Arc::clone(&self.origins));

        let again = (Arc::clone(&self.correspondents), account_id.clone());
        let cleared = self.write("Could not clear the mail account", move |transaction, _| {
            // Forgotten here, so that it happens even when the caller stopped waiting.
            correspondents.forget(&account_id);
            origins.forget_account(&account_id);

            mailboxes::clear_account(transaction, &account_id)
        });

        Box::pin(async move {
            cleared.await?;
            // A search may have read the old rows between that and the commit.
            let (correspondents, account_id) = again;
            correspondents.forget(&account_id);

            Ok(())
        })
    }

    fn collect_orphans<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, ThreadChanges> {
        let account_id = account_id.clone();

        self.write("Could not clean up mail", move |transaction, now| {
            copies::collect_orphans(transaction, &account_id, now)
        })
    }

    fn copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, HashMap<MessageId, TakenCopies>> {
        Box::pin(std::future::ready(self.origins.of(account_id, message_ids)))
    }

    fn find_attachment<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_id: &'a MessageId,
        section: &'a str,
    ) -> Answer<'a, Option<StoredAttachment>> {
        let (account_id, message_id) = (account_id.clone(), message_id.clone());
        let section = section.to_owned();

        self.read("Could not find the attachment", move |connection| {
            copies::find_attachment(connection, &account_id, &message_id, &section)
        })
    }

    fn forget_copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, ()> {
        self.remember_copy_origins(account_id, message_ids, &[], "")
    }

    fn get_account<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, Option<MailAccount>> {
        let account_id = account_id.clone();

        self.read("Could not load the mail account", move |connection| {
            mailboxes::account(connection, &account_id)
        })
    }

    fn get_mailboxes<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, Vec<MailboxRecord>> {
        let account_id = account_id.clone();

        self.read("Could not load mailboxes", move |connection| {
            mailboxes::all(connection, &account_id)
        })
    }

    fn location_uids<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        from: Option<Uid>,
    ) -> Answer<'a, Vec<Uid>> {
        let (account_id, path) = (account_id.clone(), path.to_owned());

        self.read("Could not load cached mail", move |connection| {
            copies::uids(connection, &account_id, &path, from)
        })
    }

    fn mailbox_counts<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
    ) -> Answer<'a, MailboxCounts> {
        let (account_id, path) = (account_id.clone(), path.to_owned());

        self.read("Could not count cached mail", move |connection| {
            copies::counts(connection, &account_id, &path)
        })
    }

    fn relist_hidden<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, ThreadChanges> {
        let account_id = account_id.clone();

        self.write(
            "Could not list conversations again",
            move |transaction, now| copies::relist_hidden(transaction, &account_id, now),
        )
    }

    fn remember_copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        moved: &'a [MessageId],
        origins: &'a [CopyOrigin],
        held_in: &'a str,
    ) -> Fut<'a, ()> {
        self.origins.remember(account_id, moved, origins, held_in);

        Box::pin(std::future::ready(()))
    }

    fn remove_label<'a>(
        &'a self,
        account_id: &'a AccountId,
        label_id: &'a LabelId,
    ) -> Answer<'a, ThreadChanges> {
        let (account_id, label_id) = (account_id.clone(), label_id.clone());

        self.write("Could not remove a label", move |transaction, now| {
            mailboxes::remove_label(transaction, &account_id, &label_id, now)
        })
    }

    fn remove_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        uids: Vec<Uid>,
    ) -> Answer<'a, ThreadChanges> {
        if uids.is_empty() {
            return no_changes();
        }

        let (account_id, path) = (account_id.clone(), path.to_owned());

        self.write("Could not remove mail", move |transaction, now| {
            copies::remove(transaction, &account_id, &path, &uids, now)
        })
    }

    fn remove_messages_without_copies<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: Vec<MessageId>,
    ) -> Answer<'a, ThreadChanges> {
        if message_ids.is_empty() {
            return no_changes();
        }

        let account_id = account_id.clone();

        self.write("Could not delete mail", move |transaction, now| {
            copies::delete_messages_without_copies(transaction, &account_id, message_ids, now)
        })
    }

    fn rename_label<'a>(
        &'a self,
        account_id: &'a AccountId,
        rename: LabelRename,
    ) -> Answer<'a, ThreadChanges> {
        let account_id = account_id.clone();

        self.write("Could not rename a label", move |transaction, now| {
            mailboxes::rename_label(transaction, &account_id, &rename, now)
        })
    }

    fn replace_mailboxes<'a>(
        &'a self,
        account_id: &'a AccountId,
        mailboxes: Vec<MailboxRecord>,
        labels: Vec<UserLabel>,
    ) -> Answer<'a, ThreadChanges> {
        let account_id = account_id.clone();

        self.write("Could not save mailboxes", move |transaction, now| {
            mailboxes::replace(transaction, &account_id, &mailboxes, &labels, now)
        })
    }

    fn reset_mailbox<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        progress: MailboxProgress,
    ) -> Answer<'a, ThreadChanges> {
        let (account_id, path) = (account_id.clone(), path.to_owned());

        self.write("Could not reset a mailbox", move |transaction, now| {
            mailboxes::reset(transaction, &account_id, &path, &progress, now)
        })
    }

    fn save_bodies<'a>(
        &'a self,
        account_id: &'a AccountId,
        bodies: Vec<MessageBodies>,
    ) -> Answer<'a, ThreadChanges> {
        if bodies.is_empty() {
            return no_changes();
        }

        Box::pin(async move {
            let known = {
                let account_id = account_id.clone();
                let ids: Vec<MessageId> =
                    bodies.iter().map(|body| body.message_id.clone()).collect();

                self.read("Could not load messages", move |connection| {
                    bodies::Known::load(connection, &account_id, &ids)
                })
                .await?
            };
            // Off the runtime's threads and before the transaction, so it holds up neither
            // sockets nor other writes. It can only fail by panicking on what a sender wrote.
            let prepared = tokio::task::spawn_blocking(move || known.prepare(bodies))
                .await
                .map_err(|_| MailError::Store {
                    message: "Could not prepare message bodies".to_owned(),
                })?;
            let account_id = account_id.clone();

            self.write("Could not save message bodies", move |transaction, now| {
                bodies::save(transaction, &account_id, &prepared, now)
            })
            .await
        })
    }

    fn thread_body_candidates<'a>(
        &'a self,
        account_id: &'a AccountId,
        thread_id: &'a ThreadId,
    ) -> Answer<'a, Vec<BodyCandidate>> {
        let (account_id, thread_id) = (account_id.clone(), thread_id.clone());

        self.read("Could not load pending mail", move |connection| {
            bodies::thread_candidates(connection, &account_id, &thread_id)
        })
    }

    fn thread_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        thread_ids: &'a [ThreadId],
    ) -> Answer<'a, Vec<ThreadLocation>> {
        let (account_id, thread_ids) = (account_id.clone(), thread_ids.to_vec());

        self.read("Could not load the conversation", move |connection| {
            copies::of_threads(connection, &account_id, thread_ids)
        })
    }

    fn message_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Answer<'a, Vec<ThreadLocation>> {
        let (account_id, message_ids) = (account_id.clone(), message_ids.to_vec());

        self.read("Could not load the conversation", move |connection| {
            copies::of_messages(connection, &account_id, message_ids)
        })
    }

    fn uid_window_start<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        below: Uid,
        count: u32,
    ) -> Answer<'a, Option<Uid>> {
        let (account_id, path) = (account_id.clone(), path.to_owned());

        self.read("Could not load cached mail", move |connection| {
            copies::uid_window_start(connection, &account_id, &path, below, count)
        })
    }
}
