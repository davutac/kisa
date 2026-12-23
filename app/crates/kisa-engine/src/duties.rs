//! What an account's loop works through, and what the UI is told of its phase.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kisa_contracts::IndexStatus;
use kisa_mail::Fut;
use kisa_mail::ids::AccountId;
use kisa_mail::watch::MailboxWatchOutcome;
use tokio_util::sync::CancellationToken;

use crate::Engine;
use crate::error::EngineError;
use crate::worker::{CycleOutcome, Duties, Pacing, PassEnded, Phase, WatchEnd, Worker};

pub(crate) const PACING: Pacing = Pacing {
    news: Duration::from_secs(5),
    poll: Duration::from_secs(2 * 60),
    retries: &[
        Duration::from_secs(5),
        Duration::from_secs(15),
        Duration::from_secs(60),
        Duration::from_secs(5 * 60),
    ],
};

pub(crate) struct AccountDuties {
    account_id: AccountId,
    engine: Engine,
    told: Mutex<Told>,
    /// The last wait ended because the server was ahead of the cache. The next one does not
    /// compare them first, so a server whose answers never settle gets a real wait in between.
    was_server_ahead: AtomicBool,
    worker: Arc<Worker>,
}

/// What the UI was last told of the loop.
#[derive(Clone, Copy, Default)]
struct Told {
    index_status: Option<IndexStatus>,
    is_syncing: bool,
}

impl AccountDuties {
    pub fn new(engine: Engine, account_id: AccountId, worker: Arc<Worker>) -> Self {
        Self {
            account_id,
            engine,
            told: Mutex::default(),
            was_server_ahead: AtomicBool::new(false),
            worker,
        }
    }
}

impl Duties for AccountDuties {
    fn cycle<'a>(&'a self, pass_ended: PassEnded<'a>) -> Fut<'a, CycleOutcome> {
        Box::pin(async move {
            self.engine
                .background_cycle(&self.account_id, pass_ended)
                .await
                .unwrap_or_else(CycleOutcome::from)
        })
    }

    fn watch(&self, stop: CancellationToken) -> Fut<'_, Result<WatchEnd, EngineError>> {
        Box::pin(async move {
            // A wait that fails leaves this false, so the one after it compares again.
            let compare = !self.was_server_ahead.swap(false, Ordering::Relaxed);
            let ended = self
                .engine
                .watch_account(&self.account_id, compare, &stop)
                .await?;
            self.was_server_ahead
                .store(ended == MailboxWatchOutcome::Ahead, Ordering::Relaxed);

            Ok(match ended {
                MailboxWatchOutcome::Unavailable => WatchEnd::Unavailable,
                MailboxWatchOutcome::Ahead
                | MailboxWatchOutcome::Arrived
                | MailboxWatchOutcome::Quiet => WatchEnd::Sync,
            })
        })
    }

    fn phase_changed(&self) {
        let next = Told {
            index_status: self.worker.index_status(),
            is_syncing: self.worker.phase() == Phase::Syncing,
        };
        let last = std::mem::replace(
            &mut *self.told.lock().unwrap_or_else(PoisonError::into_inner),
            next,
        );

        if last.is_syncing != next.is_syncing {
            self.engine.send_sync_status();
        }

        if last.index_status != next.index_status {
            // A cycle publishes progress only after a pass that worked, so an account refused from
            // the start would otherwise never have an entry.
            let account_id = self.account_id.clone();
            self.engine
                .start_account_work(&self.account_id, |engine| async move {
                    let _ = engine.publish_progress(&account_id, true).await;
                });
        }
    }
}

impl Drop for AccountDuties {
    fn drop(&mut self) {
        self.engine
            .workers()
            .retain(|(_, worker)| !Arc::ptr_eq(worker, &self.worker));
    }
}
