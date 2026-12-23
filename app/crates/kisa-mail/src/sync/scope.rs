//! What a piece of mail work runs with, and what it hands back.

use std::collections::HashSet;
use std::hash::Hash;

use tokio::sync::{Mutex, MutexGuard};

use crate::Fut;
use crate::errors::MailError;
use crate::ids::AccountId;
use crate::session::ImapSession;
use crate::store::{DialectKind, MailStore, ThreadChanges};
use crate::sync::{Discovery, DriftMemory};

/// One account's cache and one connection to its server.
pub struct SyncScope<'a> {
    pub account_id: AccountId,
    pub dialect: DialectKind,
    pub store: &'a dyn MailStore,
    pub session: &'a mut dyn ImapSession,
    /// Taken for one step that writes cached copies at a time by a full pass and by the refreshes
    /// of a wait, which run too long to keep the account's other writers out throughout. Left out
    /// by a caller that holds the lock around all of its work, which would otherwise wait for
    /// itself.
    pub cache_lock: Option<&'a Mutex<()>>,
    /// Set by the background pass. Without it a pass does not check for drift.
    pub drift: Option<&'a mut DriftMemory>,
    pub observer: Option<&'a dyn SyncObserver>,
}

impl<'a> SyncScope<'a> {
    /// A scope that takes no lock, checks no drift and tells nobody.
    pub fn new(
        account_id: AccountId,
        dialect: DialectKind,
        store: &'a dyn MailStore,
        session: &'a mut dyn ImapSession,
    ) -> Self {
        Self {
            account_id,
            dialect,
            store,
            session,
            cache_lock: None,
            drift: None,
            observer: None,
        }
    }

    /// The cache's turn, for one step.
    pub(crate) fn take_turn(&self) -> impl Future<Output = Option<MutexGuard<'a, ()>>> + use<'a> {
        let lock = self.cache_lock;

        async move {
            match lock {
                Some(lock) => Some(lock.lock().await),
                None => None,
            }
        }
    }

    /// A refusal in fixed words for the user.
    pub(crate) fn refusal(&self, message: impl Into<String>) -> MailError {
        MailError::Protocol {
            account_id: self.account_id.clone(),
            message: message.into(),
        }
    }
}

/// Told what work saved, so that it can be shown and announced.
pub trait SyncObserver: Send + Sync {
    /// What a full pass's discovery saved, as soon as it is saved: a later step of the pass may
    /// fail, and the next pass finds no difference to report again. The pass's own result leaves
    /// these changes out.
    fn discovered<'s>(&'s self, discovery: &'s Discovery) -> Fut<'s, ()>;

    /// What one refresh changed, during a wait ([`watch_for_news`](crate::watch::watch_for_news)).
    /// The connection is free meanwhile, to read the text of new mail. A failure ends the wait.
    fn refreshed<'s>(
        &'s self,
        scope: &'s mut SyncScope<'_>,
        changes: ThreadChanges,
    ) -> Fut<'s, Result<(), MailError>>;

    /// What a pass or a refresh had saved when it failed. Its failure takes its result with it
    /// while the mail stays cached, so the next pass finds nothing new there to report: this is
    /// the one moment that mail can be shown and announced. Not called when the work is
    /// cancelled, as it is for an account being disconnected.
    fn salvaged(&self, saved: ThreadChanges) -> Fut<'_, ()>;
}

/// Joins changes into one. A conversation removed by any of them is not also changed.
pub fn merge_thread_changes(all: impl IntoIterator<Item = ThreadChanges>) -> ThreadChanges {
    let mut merged = ThreadChanges::default();

    for changes in all {
        merged.arrived.extend(changes.arrived);
        merged.changed.extend(changes.changed);
        merged.removed.extend(changes.removed);
    }

    retain_first(&mut merged.arrived);
    retain_first(&mut merged.changed);
    retain_first(&mut merged.removed);
    let removed: HashSet<_> = merged.removed.iter().collect();
    merged.changed.retain(|thread| !removed.contains(thread));

    merged
}

fn retain_first<T: Clone + Eq + Hash>(items: &mut Vec<T>) {
    let mut seen = HashSet::with_capacity(items.len());
    items.retain(|item| seen.insert(item.clone()));
}

/// The same changes without new-mail arrivals, for writes of old mail.
pub(super) fn without_arrivals(changes: ThreadChanges) -> ThreadChanges {
    ThreadChanges {
        arrived: Vec::new(),
        ..changes
    }
}

/// Ends steps that saved `saved` along the way: their merged result, or their failure once what
/// they had saved is handed over. Work that is cancelled never gets here.
pub(crate) async fn settle(
    observer: Option<&dyn SyncObserver>,
    saved: Vec<ThreadChanges>,
    ended: Result<(), MailError>,
) -> Result<ThreadChanges, MailError> {
    let changes = merge_thread_changes(saved);

    if let Err(failure) = ended {
        if let Some(observer) = observer
            && !(changes.changed.is_empty() && changes.removed.is_empty())
        {
            observer.salvaged(changes).await;
        }

        return Err(failure);
    }

    Ok(changes)
}
