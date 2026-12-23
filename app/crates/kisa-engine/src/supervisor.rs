//! Who may work on an account, and how that work is stopped.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kisa_mail::ids::AccountId;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TaskTrackerToken;

/// Runs every piece of work that reads or writes an account's mail, so that disconnecting the
/// account can stop all of it and wait for it before anything is deleted.
pub(crate) struct Supervisor {
    accounts: Mutex<HashMap<AccountId, AccountWork>>,
    runtime: Handle,
}

#[derive(Default)]
struct AccountWork {
    running: TaskTracker,
    stop: CancellationToken,
    /// Work starts only while there is none.
    suspensions: usize,
}

/// Why work gave no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkEnded {
    Panicked,
    /// The account is suspended, or was while the work ran.
    Suspended,
}

/// Leave to work on an account. The account cannot finish being suspended while one lives.
struct Admission {
    running: TaskTrackerToken,
    stop: CancellationToken,
}

impl Admission {
    /// Works until done or stopped. The admission outlives the work, so that whoever waits for it
    /// finds everything the work held let go.
    async fn work<T>(self, work: impl Future<Output = T>) -> Option<T> {
        let Self {
            running: _running,
            stop,
        } = self;

        stop.run_until_cancelled_owned(work).await
    }
}

impl Supervisor {
    pub fn new(runtime: Handle) -> Arc<Self> {
        Arc::new(Self {
            accounts: Mutex::default(),
            runtime,
        })
    }

    /// Runs work in a task of its own and waits for it. Suspending the account cuts it short.
    /// Dropping the returned future does not: it only stops waiting.
    pub async fn run<T: Send + 'static>(
        &self,
        account_id: &AccountId,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, WorkEnded> {
        let admission = self.admit(account_id).ok_or(WorkEnded::Suspended)?;

        match self.runtime.spawn(admission.work(work)).await {
            Ok(answer) => answer.ok_or(WorkEnded::Suspended),
            Err(_) => Err(WorkEnded::Panicked),
        }
    }

    /// Runs work that must not be cut short once begun, such as handing a message to a server.
    /// Not even suspending the account ends it, but that waits for it.
    pub async fn run_to_end<T: Send + 'static>(
        &self,
        account_id: &AccountId,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, WorkEnded> {
        let Admission { running, .. } = self.admit(account_id).ok_or(WorkEnded::Suspended)?;
        let task = self.runtime.spawn(async move {
            let _running = running;

            work.await
        });

        task.await.map_err(|_| WorkEnded::Panicked)
    }

    /// Starts work nobody waits for. It does not start while the account is suspended.
    pub fn start(&self, account_id: &AccountId, work: impl Future<Output = ()> + Send + 'static) {
        if let Some(admission) = self.admit(account_id) {
            self.runtime.spawn(admission.work(work));
        }
    }

    fn admit(&self, account_id: &AccountId) -> Option<Admission> {
        let mut accounts = self.accounts();
        let account = accounts.entry(account_id.clone()).or_default();

        (account.suspensions == 0).then(|| Admission {
            running: account.running.token(),
            stop: account.stop.clone(),
        })
    }

    /// Stops the account's work and waits until all of it has ended. None starts again until every
    /// suspension of the account has been dropped.
    pub async fn suspend(self: &Arc<Self>, account_id: &AccountId) -> Suspension {
        let (suspension, running) = {
            let mut accounts = self.accounts();
            let account = accounts.entry(account_id.clone()).or_default();
            account.suspensions += 1;
            account.stop.cancel();
            account.running.close();

            (
                Suspension {
                    account_id: account_id.clone(),
                    supervisor: Arc::clone(self),
                },
                account.running.clone(),
            )
        };
        running.wait().await;

        suspension
    }

    pub fn is_suspended(&self, account_id: &AccountId) -> bool {
        self.accounts()
            .get(account_id)
            .is_some_and(|account| account.suspensions > 0)
    }

    pub fn active_accounts(&self) -> Vec<AccountId> {
        self.accounts()
            .iter()
            .filter(|(_, account)| !account.running.is_empty())
            .map(|(account_id, _)| account_id.clone())
            .collect()
    }

    fn resume(&self, account_id: &AccountId) {
        let mut accounts = self.accounts();

        if let Some(account) = accounts.get_mut(account_id) {
            account.suspensions -= 1;

            if account.suspensions == 0 {
                account.stop = CancellationToken::new();
                account.running.reopen();
            }
        }
    }

    fn accounts(&self) -> MutexGuard<'_, HashMap<AccountId, AccountWork>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps an account's work from starting for as long as it lives.
#[must_use = "dropping it lets the account's work start again"]
pub(crate) struct Suspension {
    account_id: AccountId,
    supervisor: Arc<Supervisor>,
}

impl Drop for Suspension {
    fn drop(&mut self) {
        self.supervisor.resume(&self.account_id);
    }
}

#[cfg(test)]
mod tests;
