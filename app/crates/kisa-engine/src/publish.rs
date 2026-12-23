//! Telling the UI what changed.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::PoisonError;

use kisa_contracts::{KisaEvent, ThreadKey, ThreadListChange};
use kisa_mail::ids::{AccountId, ThreadId};
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::{Discovery, SyncObserver, SyncScope};
use kisa_mail::{Fut, MailError};
use kisa_store::reads::{read_thread_summaries, read_unread_badge_count};
use kisa_store::sql::to_mail_error;

use crate::Engine;
use crate::arrivals::TextSource;
use crate::worker::Phase;

/// Conversations one event brings up to date. Older ones arrive through paging.
const MAX_UPSERTS: usize = 200;

impl Engine {
    /// Tells the lists about changed conversations, the newest of them, and about every removed
    /// one. A reload is never asked for: it would put a scrolled list back at the top.
    ///
    /// Those in `acted_on` come first. The UI stops showing its own guess at them once the user's
    /// action is answered, so theirs are the ones that must not be cut.
    pub async fn publish_changes(
        &self,
        account_id: &AccountId,
        changes: &ThreadChanges,
        acted_on: &[ThreadId],
    ) -> Result<(), MailError> {
        if changes.changed.is_empty() && changes.removed.is_empty() {
            return Ok(());
        }

        let _in_order = self.0.publishing.lock().await;
        let mut summaries = read_thread_summaries(self.db(), account_id, &changes.changed)
            .await
            .map_err(to_mail_error)?;
        let acted_on: HashSet<&ThreadId> = acted_on.iter().collect();
        summaries.sort_by_key(|thread| {
            (
                !acted_on.contains(&thread.thread_id),
                Reverse(thread.latest_at),
            )
        });
        summaries.truncate(MAX_UPSERTS);

        let list: Vec<ThreadListChange> = summaries
            .into_iter()
            .map(ThreadListChange::Upsert)
            .chain(changes.removed.iter().map(|thread_id| {
                ThreadListChange::Remove(ThreadKey {
                    account_id: account_id.clone(),
                    thread_id: thread_id.clone(),
                })
            }))
            .collect();

        self.0.options.notifier.lists_changed(&list);
        self.send(KisaEvent::ThreadListUpdated { changes: list });
        self.count_unread().await;

        Ok(())
    }

    /// Brings the unread badge up to date, as when a list of accounts or their mail changed.
    pub async fn refresh_unread_badge(&self) {
        let _in_order = self.0.publishing.lock().await;
        self.count_unread().await;
    }

    async fn count_unread(&self) {
        // One that cannot be counted now is counted at the next change.
        if let Ok(count) = read_unread_badge_count(self.db()).await {
            self.0.options.shell.set_unread_badge(count);
        }
    }

    pub(crate) fn publish_label_catalog_changed(&self, account_id: &AccountId) {
        self.send(KisaEvent::LabelCatalogChanged {
            account_id: account_id.clone(),
        });
    }

    /// The accounts whose loop is in its catch-up pass right now.
    pub fn sync_status(&self) -> Vec<AccountId> {
        self.workers()
            .iter()
            .filter(|(_, worker)| worker.phase() == Phase::Syncing)
            .map(|(account_id, _)| account_id.clone())
            .collect()
    }

    pub(crate) fn send_sync_status(&self) {
        let _in_order = self
            .0
            .sync_status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        self.send(KisaEvent::SyncStatusChanged {
            account_ids: self.sync_status(),
        });
    }

    pub(crate) fn send(&self, event: KisaEvent) {
        self.0.options.events.send(event);
    }

    /// Shows what a refresh during a wait changed, or what failed work had saved, and announces
    /// mail it was the first to see: the pass that follows takes that mail as known.
    async fn publish_refreshed(
        &self,
        account_id: &AccountId,
        changes: ThreadChanges,
        source: TextSource<'_, '_>,
    ) -> Result<(), MailError> {
        if self
            .publish_changes(account_id, &changes, &[])
            .await
            .is_err()
        {
            tracing::warn!("Could not announce changed mail");
        }

        self.announce_arrivals(account_id, &changes.arrived, source)
            .await
    }
}

/// Publishes what mail work saves along the way.
pub(crate) struct Announcer {
    account_id: AccountId,
    engine: Engine,
}

impl Announcer {
    pub fn new(engine: Engine, account_id: AccountId) -> Self {
        Self { account_id, engine }
    }
}

impl SyncObserver for Announcer {
    fn discovered<'s>(&'s self, discovery: &'s Discovery) -> Fut<'s, ()> {
        Box::pin(async move {
            if discovery.labels_changed {
                // A folder or label added, renamed or deleted elsewhere.
                self.engine.publish_label_catalog_changed(&self.account_id);
            }

            if self
                .engine
                .publish_changes(&self.account_id, &discovery.changes, &[])
                .await
                .is_err()
            {
                tracing::warn!("Could not announce changed mailboxes");
            }
        })
    }

    fn refreshed<'s>(
        &'s self,
        scope: &'s mut SyncScope<'_>,
        changes: ThreadChanges,
    ) -> Fut<'s, Result<(), MailError>> {
        Box::pin(async move {
            self.engine
                .publish_refreshed(&self.account_id, changes, TextSource::Session(scope))
                .await
        })
    }

    fn salvaged(&self, saved: ThreadChanges) -> Fut<'_, ()> {
        Box::pin(async move {
            // The connection that failed is no source of text any more.
            let _ = self
                .engine
                .publish_refreshed(&self.account_id, saved, TextSource::None)
                .await;
        })
    }
}
