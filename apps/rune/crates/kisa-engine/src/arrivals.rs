//! New mail: telling the user, and handing new conversations to automatic labelling.

use kisa_contracts::{MessageId, ThreadId};
use kisa_db::StoreError;
use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::store::{BodyCandidate, BodyCandidateQuery, MailAccount, MailStore, ThreadChanges};
use kisa_mail::sync::{SyncScope, fetch_bodies};
use kisa_store::reads::{NotificationMessage, read_notification_messages};
use kisa_store::sql::{Id, query_all, to_json, to_mail_error};

use crate::Engine;

/// Where the text of new mail can be read, for a notification that would name a code in it.
pub(crate) enum TextSource<'s, 'a> {
    /// The work that found the mail lost its connection.
    None,
    /// The connection that found it, free meanwhile. The cache's turn is not held.
    Session(&'s mut SyncScope<'a>),
    /// The account's foreground lane.
    Foreground(&'s MailAccount),
}

impl Engine {
    /// Tells the user about mail that arrived. `arrived` is what an incremental sync cached for the
    /// first time; of that, only unread mail in the Inbox is news.
    ///
    /// Fails only as the source did, so that whoever holds its connection learns of it.
    pub(crate) async fn announce_arrivals(
        &self,
        account_id: &AccountId,
        arrived: &[MessageId],
        source: TextSource<'_, '_>,
    ) -> Result<(), MailError> {
        if arrived.is_empty() {
            return Ok(());
        }

        let notified = match self.notify_arrivals(account_id, arrived, source).await {
            // The cache failing costs a notification, not the connection.
            Err(MailError::Store { .. }) => Ok(()),
            notified => notified,
        };

        if self.0.options.categorizer.is_enabled(account_id).await {
            let threads = self
                .new_inbox_threads(account_id, arrived)
                .await
                .unwrap_or_default();

            if !threads.is_empty() {
                self.0.options.categorizer.new_threads(account_id, threads);
            }
        }

        notified
    }

    async fn notify_arrivals(
        &self,
        account_id: &AccountId,
        arrived: &[MessageId],
        source: TextSource<'_, '_>,
    ) -> Result<(), MailError> {
        if !self.0.options.notifier.is_supported() {
            return Ok(());
        }

        let messages = self.notification_messages(account_id, arrived).await?;

        if matches!(source, TextSource::None) {
            self.notify(messages).await;

            return Ok(());
        }

        let (pending, ready): (Vec<_>, Vec<_>) =
            messages.into_iter().partition(|message| message.needs_body);
        self.notify(ready).await;

        if pending.is_empty() {
            return Ok(());
        }

        let pending: Vec<MessageId> = pending
            .into_iter()
            .map(|message| message.message_id)
            .collect();
        let fetched = self.fetch_text_of(account_id, &pending, source).await;

        // Asked again even after a failed fetch: the mail is still news, and it may have been read
        // or moved meanwhile.
        if let Ok(messages) = self.notification_messages(account_id, &pending).await {
            self.notify(messages).await;
        }

        fetched
    }

    async fn notification_messages(
        &self,
        account_id: &AccountId,
        message_ids: &[MessageId],
    ) -> Result<Vec<NotificationMessage>, MailError> {
        read_notification_messages(self.db(), account_id, message_ids)
            .await
            .map_err(to_mail_error)
    }

    async fn notify(&self, messages: Vec<NotificationMessage>) {
        if !messages.is_empty() {
            self.0.options.notifier.show(self, messages).await;
        }
    }

    async fn fetch_text_of(
        &self,
        account_id: &AccountId,
        message_ids: &[MessageId],
        source: TextSource<'_, '_>,
    ) -> Result<(), MailError> {
        let candidates = self
            .0
            .store
            .body_candidates(
                account_id,
                BodyCandidateQuery {
                    // At most as many as notifications are read at a time.
                    limit: u32::try_from(message_ids.len()).unwrap_or(u32::MAX),
                    message_ids: Some(message_ids.to_vec()),
                    received_after: None,
                },
            )
            .await?;

        if candidates.is_empty() {
            return Ok(());
        }

        let changes = match source {
            TextSource::None => None,
            TextSource::Session(scope) => fetch_bodies(scope, &candidates).await?,
            TextSource::Foreground(account) => {
                self.fetch_in_foreground(account, &candidates).await?
            }
        };

        match changes {
            Some(changes) => self.publish_changes(account_id, &changes, &[]).await,
            None => Ok(()),
        }
    }

    async fn fetch_in_foreground(
        &self,
        account: &MailAccount,
        candidates: &[BodyCandidate],
    ) -> Result<Option<ThreadChanges>, MailError> {
        let mut session = self.foreground_session(account).await?;
        let fetched = fetch_bodies(&mut session.scope(), candidates).await;

        session.finish(fetched).await
    }

    /// Inbox conversations that had no message before: every message they have just arrived.
    async fn new_inbox_threads(
        &self,
        account_id: &AccountId,
        arrived: &[MessageId],
    ) -> Result<Vec<ThreadId>, StoreError> {
        let (account_id, arrived) = (account_id.clone(), to_json(arrived));

        self.db()
            .read("Could not load new mail", move |connection| {
                query_all(
                    connection,
                    "WITH arrived AS (
                       SELECT thread_id, count(*) AS messages FROM mail_messages
                       WHERE account_id = ?1
                         AND message_id IN (SELECT value FROM json_each(?2))
                       GROUP BY thread_id
                     )
                     SELECT mail_threads.thread_id FROM arrived
                     JOIN mail_threads
                       ON mail_threads.account_id = ?1
                      AND mail_threads.thread_id = arrived.thread_id
                     WHERE mail_threads.is_in_inbox = 1
                       AND mail_threads.message_count = arrived.messages",
                    [account_id.as_str(), &arrived],
                    |row| row.get(0).map(|Id(thread_id)| thread_id),
                )
            })
            .await
    }
}
