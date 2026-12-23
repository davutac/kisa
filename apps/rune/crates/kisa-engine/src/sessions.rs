//! An account's connections to its IMAP server: opened when needed, kept a while, never shared.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::future::join_all;
use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::session::{ImapAuth, ImapConnectRequest, ImapConnector, ImapSession};
use kisa_mail::store::MailAccount;
use tokio::runtime::Handle;
use tokio::sync::OwnedMutexGuard;
use tokio::task::{AbortHandle, JoinHandle};
use tokio_util::task::TaskTracker;

use crate::ports::SignIns;

/// An unused connection is closed after this long.
const IDLE_CLOSE: Duration = Duration::from_secs(2 * 60);

/// Each account has at most one connection for each of these, so a conversation the user opens
/// never queues behind a long background fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SessionLane {
    Background,
    Foreground,
    /// Only ever waits for a second mailbox's news, beside the background lane's wait.
    Watch,
}

impl SessionLane {
    const ALL: [Self; 3] = [Self::Background, Self::Foreground, Self::Watch];
}

pub(crate) struct Sessions {
    connector: Arc<dyn ImapConnector>,
    /// Sessions being closed. Always "closed" itself, so that waiting for it ends once it is empty.
    goodbyes: TaskTracker,
    pools: Mutex<HashMap<(AccountId, SessionLane), Arc<Pool>>>,
    runtime: Handle,
    sign_ins: Arc<dyn SignIns>,
    /// How often the computer has slept.
    sleeps: AtomicU64,
}

#[derive(Default)]
struct Pool {
    idle: Mutex<Idle>,
    /// Held for as long as the lane's connection is in use.
    turn: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
struct Idle {
    /// The account's connections were closed for good. One still in use is not kept after it.
    is_retired: bool,
    session: Option<(Box<dyn ImapSession>, AbortHandle)>,
}

impl Pool {
    fn idle(&self) -> MutexGuard<'_, Idle> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the unused connection, and with it the timer that would close it.
    fn take(&self) -> Option<Box<dyn ImapSession>> {
        let (session, timer) = self.idle().session.take()?;
        timer.abort();

        Some(session)
    }
}

impl Sessions {
    pub fn new(
        connector: Arc<dyn ImapConnector>,
        sign_ins: Arc<dyn SignIns>,
        runtime: Handle,
    ) -> Arc<Self> {
        let goodbyes = TaskTracker::new();
        goodbyes.close();

        Arc::new(Self {
            connector,
            goodbyes,
            pools: Mutex::default(),
            runtime,
            sign_ins,
            sleeps: AtomicU64::new(0),
        })
    }

    /// The lane's connection, for one piece of work at a time, opened when there is none.
    ///
    /// Lock order: a lane first, then the account's cache lock. Never lease while holding that.
    pub async fn lease(
        self: &Arc<Self>,
        account: &MailAccount,
        lane: SessionLane,
    ) -> Result<Lease, MailError> {
        let pool = Arc::clone(
            self.pools()
                .entry((account.account_id.clone(), lane))
                .or_default(),
        );
        let turn = Arc::clone(&pool.turn).lock_owned().await;
        let sleeps = self.sleeps.load(Ordering::Relaxed);

        let session = match pool.take() {
            Some(session) if session.is_usable() => session,
            unusable => {
                if let Some(session) = unusable {
                    self.say_goodbye(session);
                }

                self.open(account).await?
            }
        };

        Ok(Lease {
            pool,
            session: Some(session),
            sessions: Arc::clone(self),
            sleeps,
            _turn: turn,
        })
    }

    /// Connects with the account's sign-in. An access token can stop working before its time, so
    /// one a server refuses is renewed and tried once more. A refused password, a refused fresh
    /// token or a refused renewal is the account itself being turned away.
    async fn open(&self, account: &MailAccount) -> Result<Box<dyn ImapSession>, MailError> {
        let auth = self.sign_ins.resolve(account).await?;
        let is_renewable = matches!(auth, ImapAuth::OAuth { .. });

        match self.connect(account, auth).await {
            Err(MailError::Auth { .. }) if is_renewable => {
                let renewed = self.sign_ins.resolve(account).await?;

                self.connect(account, renewed).await
            }
            connected => connected,
        }
    }

    async fn connect(
        &self,
        account: &MailAccount,
        auth: ImapAuth,
    ) -> Result<Box<dyn ImapSession>, MailError> {
        let connected = self
            .connector
            .connect(ImapConnectRequest {
                account_id: account.account_id.clone(),
                auth: auth.clone(),
                server: account.imap.clone(),
            })
            .await;

        if let Err(MailError::Auth { .. }) = connected {
            self.sign_ins.refused(&account.account_id, &auth).await;
        }

        connected
    }

    /// Closes the account's unused connections and keeps none that is still in use. It finishes
    /// even if the returned future is dropped.
    pub async fn close_account(&self, account_id: &AccountId) {
        let goodbyes: Vec<_> = {
            let mut pools = self.pools();

            SessionLane::ALL
                .iter()
                .filter_map(|lane| pools.remove(&(account_id.clone(), *lane)))
                .filter_map(|pool| {
                    pool.idle().is_retired = true;

                    pool.take()
                })
                .map(|session| self.say_goodbye(session))
                .collect()
        };
        // Each says goodbye to its server, so together rather than one round trip after another.
        join_all(goodbyes).await;
    }

    /// Closes everything, and waits for the connections already being closed.
    pub async fn close_all(&self) {
        let accounts: Vec<AccountId> = self.pools().keys().map(|(id, _)| id.clone()).collect();
        join_all(accounts.iter().map(|account| self.close_account(account))).await;
        self.goodbyes.wait().await;
    }

    /// Gives up every connection opened before the computer slept: its server has usually hung up
    /// without a word reaching us, and using it would only wait for a timeout.
    pub fn computer_slept(&self) {
        self.sleeps.fetch_add(1, Ordering::Relaxed);

        for pool in self.pools().values() {
            if let Some(session) = pool.take() {
                self.say_goodbye(session);
            }
        }
    }

    /// In a task of its own, so that it finishes whoever stops waiting for it.
    fn say_goodbye(&self, session: Box<dyn ImapSession>) -> JoinHandle<()> {
        self.goodbyes.spawn_on(session.close(), &self.runtime)
    }

    fn pools(&self) -> MutexGuard<'_, HashMap<(AccountId, SessionLane), Arc<Pool>>> {
        self.pools.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A connection in use. Dropped without [`settle`](Self::settle), as when its work is cancelled or
/// panics, the connection is closed: what state it was left in is unknown.
pub(crate) struct Lease {
    pool: Arc<Pool>,
    /// Taken only when the lease ends.
    session: Option<Box<dyn ImapSession>>,
    sessions: Arc<Sessions>,
    sleeps: u64,
    _turn: OwnedMutexGuard<()>,
}

impl Lease {
    pub fn session(&mut self) -> &mut dyn ImapSession {
        self.session
            .as_deref_mut()
            .expect("a lease holds its session until it ends")
    }

    /// Ends the lease with what came of its work. The connection is kept for the next piece of
    /// work, unless the failure means that it is lost or that the server wants to be left alone;
    /// the next lease then opens a new one, with a renewed sign-in.
    pub async fn settle<T>(mut self, ended: Result<T, MailError>) -> Result<T, MailError> {
        let Some(session) = self.session.take() else {
            return ended;
        };
        let ends_session = matches!(
            ended,
            Err(MailError::Auth { .. }
                | MailError::Connection { .. }
                | MailError::Throttled { .. })
        );
        let has_slept = self.sessions.sleeps.load(Ordering::Relaxed) != self.sleeps;

        if ends_session || has_slept || !session.is_usable() {
            // The lane stays taken until the old connection is gone.
            let _ = self.sessions.say_goodbye(session).await;
        } else if let Err(session) = self.keep(session) {
            let _ = self.sessions.say_goodbye(session).await;
        }

        ended
    }

    /// Leaves the connection for the next lease, with a timer to close it. Gives it back when the
    /// lane was closed meanwhile.
    fn keep(&self, session: Box<dyn ImapSession>) -> Result<(), Box<dyn ImapSession>> {
        let mut idle = self.pool.idle();

        if idle.is_retired {
            return Err(session);
        }

        let pool = Arc::downgrade(&self.pool);
        let sessions = Arc::downgrade(&self.sessions);
        let timer = self.sessions.runtime.spawn(async move {
            tokio::time::sleep(IDLE_CLOSE).await;

            if let (Some(pool), Some(sessions)) = (pool.upgrade(), sessions.upgrade())
                && let Some((session, _)) = pool.idle().session.take()
            {
                sessions.say_goodbye(session);
            }
        });
        idle.session = Some((session, timer.abort_handle()));

        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            self.sessions.say_goodbye(session);
        }
    }
}

#[cfg(test)]
mod tests;
