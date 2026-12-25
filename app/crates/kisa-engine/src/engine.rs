//! The engine as a whole: what it is made of, starting, stopping, and asking it to sync.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::future::join_all;
use kisa_contracts::{EpochMs, EventSink, InlineImageRetention, ShellPort};
use kisa_db::{Clock, Db, Lane};
use kisa_mail::ids::AccountId;
use kisa_mail::session::ImapConnector;
use kisa_mail::store::{MailAccount, MailStore};
use kisa_store::correspondents::CorrespondentCache;
use kisa_store::sql::{Id, query_all};
use kisa_store::store::SqliteMailStore;
use tokio::runtime::Handle;

use crate::account::AccountState;
use crate::duties::AccountDuties;
use crate::error::EngineError;
use crate::ports::{Categorizer, Notifier, SenderBrands, SignIns};
use crate::progress::Progress;
use crate::sessions::Sessions;
use crate::supervisor::Supervisor;
use crate::worker::{SyncSource, Worker};

/// Coming back to Kisa checks for mail, at most this often.
const FOCUS_SYNC_INTERVAL_MS: i64 = 30_000;

pub struct EngineOptions {
    pub brands: Arc<dyn SenderBrands>,
    pub categorizer: Arc<dyn Categorizer>,
    pub clock: Clock,
    pub connector: Arc<dyn ImapConnector>,
    pub db: Db,
    pub events: Arc<dyn EventSink>,
    /// How long the user keeps inline images that are not shown again.
    pub inline_image_retention: Arc<dyn Fn() -> InlineImageRetention + Send + Sync>,
    pub notifier: Arc<dyn Notifier>,
    pub shell: Arc<dyn ShellPort>,
    pub sign_ins: Arc<dyn SignIns>,
}

/// Clones are the same engine. Its loops keep it alive, so it lives until [`stop`](Self::stop).
#[derive(Clone)]
pub struct Engine(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub accounts: Mutex<HashMap<AccountId, Arc<AccountState>>>,
    /// Where the user's changes to mail are saved in the order they were made: see
    /// [`take_place`](Engine::take_place).
    pub line: Arc<tokio::sync::Mutex<()>>,
    /// Writes of background work, which let the user's go first.
    pub background_store: SqliteMailStore,
    pub correspondents: Arc<CorrespondentCache>,
    is_running: AtomicBool,
    last_focus_sync_at: Mutex<Option<EpochMs>>,
    pub options: EngineOptions,
    pub progress: Progress,
    /// Held from reading what the lists show until the UI is told. What one change read could
    /// otherwise be sent after what a later one read, and stay on screen.
    pub publishing: tokio::sync::Mutex<()>,
    pub runtime: Handle,
    pub sessions: Arc<Sessions>,
    pub store: SqliteMailStore,
    pub supervisor: Arc<Supervisor>,
    /// Held while the list of syncing accounts is read and sent, for the same reason.
    pub sync_status: Mutex<()>,
    /// One loop for each account, in the order they started.
    pub workers: Mutex<Vec<(AccountId, Arc<Worker>)>>,
}

impl Engine {
    /// An engine that does nothing by itself until [`start`](Self::start).
    ///
    /// Everything it does runs on the Tokio runtime this is called on, so its other methods can be
    /// called from any thread.
    pub fn new(options: EngineOptions) -> Self {
        let runtime = Handle::current();
        let correspondents = Arc::new(CorrespondentCache::default());
        let store = SqliteMailStore::new(options.db.clone(), Arc::clone(&correspondents));

        Self(Arc::new(Inner {
            accounts: Mutex::default(),
            line: Arc::default(),
            background_store: store.on_lane(Lane::Background),
            correspondents,
            is_running: AtomicBool::new(false),
            last_focus_sync_at: Mutex::default(),
            progress: Progress::default(),
            publishing: tokio::sync::Mutex::default(),
            sessions: Sessions::new(
                Arc::clone(&options.connector),
                Arc::clone(&options.sign_ins),
                runtime.clone(),
            ),
            store,
            supervisor: Supervisor::new(runtime.clone()),
            sync_status: Mutex::default(),
            workers: Mutex::default(),
            options,
            runtime,
        }))
    }

    /// Starts a loop for every connected account. Once they run, the lists hold everything the
    /// cache has: conversations an earlier build filed wrongly are listed first.
    pub async fn start(&self) {
        if self.0.is_running.swap(true, Ordering::SeqCst) {
            return;
        }

        let accounts = self
            .0
            .options
            .db
            .read("Could not load mail accounts", |connection| {
                query_all(
                    connection,
                    "SELECT account_id FROM mail_accounts ORDER BY sort_order, account_id",
                    [],
                    |row| row.get(0).map(|Id(account_id): Id<AccountId>| account_id),
                )
            })
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "no account's mail can be synced");

                Vec::new()
            });

        for account_id in &accounts {
            self.relist_hidden(account_id).await;
        }

        for account_id in &accounts {
            self.start_worker(account_id);
        }
    }

    /// Lists again what an earlier build filed under Trash or Spam although it has mail that
    /// belongs in the Inbox. A row this misses is rebuilt when its mail changes.
    async fn relist_hidden(&self, account_id: &AccountId) {
        let id = account_id.clone();
        let relisted = self
            .run_account_work(account_id, move |engine| async move {
                let _turn = engine.cache_turn(&id).await;
                let changes = engine.0.store.relist_hidden(&id).await?;

                engine.publish_changes(&id, &changes, &[]).await?;

                Ok(())
            })
            .await;

        if relisted.is_err() {
            tracing::warn!("Could not list hidden conversations again");
        }
    }

    /// Stops every account's work, waits for it, and closes every connection. For quitting: do it
    /// before the database is closed. Changes to mail that are cut short go on at the next start;
    /// give them a moment with [`finish_changes`](Self::finish_changes) first.
    pub async fn stop(&self) {
        self.0.is_running.store(false, Ordering::SeqCst);

        // Work started for an account can outlive its loop, so both are stopped.
        let mut accounts = self.0.supervisor.active_accounts();
        accounts.extend(self.workers().iter().map(|(id, _)| id.clone()));
        accounts.sort();
        accounts.dedup();
        let _suspensions = join_all(
            accounts
                .iter()
                .map(|account_id| self.0.supervisor.suspend(account_id)),
        )
        .await;
        self.0.sessions.close_all().await;
    }

    /// An account was connected, or signed in to again.
    pub fn account_connected(&self, account_id: &AccountId) {
        match self.worker(account_id) {
            Some(worker) => {
                worker.request_sync(SyncSource::AccountConnected);
                self.account_state(account_id).changes.wake();
            }
            None => self.start_worker(account_id),
        }
    }

    /// Asks an account's loop to sync, or every account's. The loop decides what that means in the
    /// phase it is in.
    pub fn request_sync(&self, account_id: Option<&AccountId>, source: SyncSource) {
        for (id, worker) in self.workers().iter() {
            if account_id.is_none_or(|asked| asked == id) {
                worker.request_sync(source);
            }
        }

        // An automatic one also follows every change that fails, which must not start it again.
        if source == SyncSource::User {
            self.retry_changes();
        }
    }

    /// The computer can reach the internet again, so what waited for that need not wait longer.
    pub fn came_online(&self) {
        self.request_sync(None, SyncSource::Automatic);
        self.retry_changes();
    }

    /// A window gained focus. The server reports on two mailboxes at most, and some servers on
    /// nothing at all, so other mail could look stale when the user returns.
    pub fn sync_on_focus(&self) {
        let now = self.now();
        let mut last = self
            .0
            .last_focus_sync_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        // An earlier time in the future is from a clock since set back.
        if last.is_none_or(|last| now < last || now - last >= FOCUS_SYNC_INTERVAL_MS) {
            *last = Some(now);
            self.request_sync(None, SyncSource::Automatic);
        }
    }

    /// The computer woke up. Call this from the system's own notice of it: nothing in the process
    /// can tell, because Tokio's clock stands still while macOS sleeps, and connections that did
    /// not outlive the sleep say nothing.
    ///
    /// Waits are measured against the clock again, connections from before are given up, and every
    /// account syncs, except one whose server asked for a longer pause than the sleep was.
    pub fn computer_woke(&self) {
        self.0.sessions.computer_slept();

        for (_, worker) in self.workers().iter() {
            worker.restart_wait();
        }

        self.came_online();
    }

    /// Runs work on an account's mail in a task of its own, which goes on if the returned future is
    /// dropped. Suspending the account stops it and waits for it, and none starts meanwhile.
    pub async fn run_account_work<T, W>(
        &self,
        account_id: &AccountId,
        work: impl FnOnce(Self) -> W,
    ) -> Result<T, EngineError>
    where
        T: Send + 'static,
        W: Future<Output = Result<T, EngineError>> + Send + 'static,
    {
        self.0
            .supervisor
            .run(account_id, work(self.clone()))
            .await?
    }

    /// The same for work that must not be cut short once begun, such as handing a message to a
    /// server: only its own end ends it. Disconnecting and quitting wait for it, so it must not
    /// wait for long.
    pub async fn finish_account_work<T, W>(
        &self,
        account_id: &AccountId,
        work: impl FnOnce(Self) -> W,
    ) -> Result<T, EngineError>
    where
        T: Send + 'static,
        W: Future<Output = Result<T, EngineError>> + Send + 'static,
    {
        self.0
            .supervisor
            .run_to_end(account_id, work(self.clone()))
            .await?
    }

    /// Starts work on an account's mail that nobody waits for. It handles its own failures, and
    /// does not start while the account is suspended.
    pub fn start_account_work<W>(&self, account_id: &AccountId, work: impl FnOnce(Self) -> W)
    where
        W: Future<Output = ()> + Send + 'static,
    {
        self.0.supervisor.start(account_id, work(self.clone()));
    }

    pub async fn require_account(
        &self,
        account_id: &AccountId,
    ) -> Result<MailAccount, EngineError> {
        self.0
            .store
            .get_account(account_id)
            .await?
            .ok_or(EngineError::NotConnected)
    }

    /// The store the engine writes with. Work beside the engine shares it, because it remembers
    /// where moved mail came from.
    pub fn store(&self) -> &SqliteMailStore {
        &self.0.store
    }

    pub(crate) fn db(&self) -> &Db {
        &self.0.options.db
    }

    pub(crate) fn now(&self) -> EpochMs {
        (self.0.options.clock)()
    }

    pub(crate) fn start_worker(&self, account_id: &AccountId) {
        let worker = {
            let mut workers = self.workers();

            if !self.0.is_running.load(Ordering::SeqCst)
                || workers.iter().any(|(id, _)| id == account_id)
            {
                return;
            }

            let worker = Arc::new(Worker::new(
                Arc::clone(&self.0.options.clock),
                crate::duties::PACING,
            ));
            workers.push((account_id.clone(), Arc::clone(&worker)));

            worker
        };
        // Takes the loop off the list when the work ends, however it does: also when it never
        // starts because the account is suspended.
        let duties = AccountDuties::new(self.clone(), account_id.clone(), Arc::clone(&worker));

        let changes = self.clone().carry_out_changes(account_id.clone());

        self.0.supervisor.start(account_id, async move {
            tokio::select! {
                () = worker.run(&duties) => {}
                () = changes => {}
            }
        });
    }

    pub(crate) fn worker(&self, account_id: &AccountId) -> Option<Arc<Worker>> {
        self.workers()
            .iter()
            .find(|(id, _)| id == account_id)
            .map(|(_, worker)| Arc::clone(worker))
    }

    pub(crate) fn workers(&self) -> MutexGuard<'_, Vec<(AccountId, Arc<Worker>)>> {
        self.0
            .workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
