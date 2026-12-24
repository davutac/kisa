//! Update lifecycle.
//!
//! Kisa looks for updates by itself, but only the user starts a download or an install. Updates are
//! best-effort: a failure returns to an earlier state, and is told only to whoever asked for that
//! step. The regular checks fail without a word.

pub mod released;
mod simulation;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use kisa_contracts::{EventSink, KisaEvent, UpdateStatus};
use tokio::time::{Instant, sleep_until};

pub use simulation::SimulatedUpdater;

const FIRST_CHECK: Duration = Duration::from_secs(3);
const CHECK_EVERY: Duration = Duration::from_hours(1);

/// Why does not matter to anyone but the log of whoever failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateFailed;

/// What came of asking for an update to be fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetched {
    /// It is here and can be installed.
    Ready,
    /// This copy of the app cannot be replaced, so the browser fetches the installer instead.
    InBrowser,
}

/// Finds, fetches and installs updates. Dropping a future gives up what it was doing.
pub trait UpdateBackend: Send + Sync {
    /// The version on offer, if it is newer than this one. Must not start fetching it.
    fn check(&self) -> BoxFuture<'_, Result<Option<String>, UpdateFailed>>;

    /// Fetches and verifies the version the last check found, reporting progress in percent.
    fn download<'a>(
        &'a self,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> BoxFuture<'a, Result<Fetched, UpdateFailed>>;

    /// Begins quitting, to restart as the version that was fetched. It must go through the app's
    /// normal closing steps, so that a message being sent is not cut off. Not failing does not mean
    /// that the app quits: the user may be asked about unsaved work, and stay.
    fn install(&self) -> BoxFuture<'_, Result<(), UpdateFailed>>;
}

/// Where updating stands, and the only place that changes it.
pub struct Updates {
    /// `None` when this build cannot update itself: demo mode, and any build that
    /// was not made to be released.
    backend: Option<Arc<dyn UpdateBackend>>,
    events: Arc<dyn EventSink>,
    status: Mutex<UpdateStatus>,
}

impl Updates {
    pub fn new(backend: Option<Arc<dyn UpdateBackend>>, events: Arc<dyn EventSink>) -> Self {
        let status = match backend {
            Some(_) => UpdateStatus::Idle,
            None => UpdateStatus::Unsupported,
        };

        Self {
            backend,
            events,
            status: Mutex::new(status),
        }
    }

    pub fn status(&self) -> UpdateStatus {
        self.lock().clone()
    }

    /// Checks shortly after the first window is up, and then every hour, until dropped.
    pub async fn check_regularly(&self) {
        if self.backend.is_none() {
            return;
        }

        let start = Instant::now();
        let mut next = start + FIRST_CHECK;
        let mut hours = 0;

        loop {
            sleep_until(next).await;
            let _ = self.check().await;
            // A check can outlast its hour, and the ones it missed are not made up for.
            while next <= Instant::now() {
                hours += 1;
                next = start + CHECK_EVERY * hours;
            }
        }
    }

    /// Looks for an update, unless one was already found or is being looked for.
    pub async fn check(&self) -> Result<UpdateStatus, UpdateFailed> {
        let Some(backend) = &self.backend else {
            return Ok(self.status());
        };
        let Some(step) = self.begin(|status| match status {
            UpdateStatus::Idle => Some(UpdateStatus::Checking),
            _ => None,
        }) else {
            return Ok(self.status());
        };

        // Dropping the step, as a failure or no update does, goes back to idle.
        match backend.check().await? {
            Some(version) => step.finish(UpdateStatus::Available { version }),
            None => drop(step),
        }

        Ok(self.status())
    }

    /// Fetches the update that was found. After a failure it is still on offer.
    pub async fn download(&self) -> Result<UpdateStatus, UpdateFailed> {
        let Some(backend) = &self.backend else {
            return Ok(self.status());
        };
        let Some(step) = self.begin(|status| match status {
            UpdateStatus::Available { version } => {
                Some(UpdateStatus::downloading(0.0, version.clone()))
            }
            _ => None,
        }) else {
            return Ok(self.status());
        };
        let UpdateStatus::Available { version } = &step.before else {
            unreachable!("a download begins only from an available update");
        };
        let version = version.clone();
        let progress = |percent| {
            let status = UpdateStatus::downloading(percent, version.clone());
            let mut current = self.lock();

            // Updaters report far more often than the shown number changes.
            if *current != status {
                self.publish(&mut current, status);
            }
        };

        match backend.download(&progress).await? {
            Fetched::Ready => step.finish(UpdateStatus::Ready { version }),
            Fetched::InBrowser => drop(step),
        }

        Ok(self.status())
    }

    /// Restarts into the update that was fetched. After a failure the next check starts over: what
    /// was fetched may be what is wrong.
    pub async fn install(&self) -> Result<(), UpdateFailed> {
        let ready = matches!(*self.lock(), UpdateStatus::Ready { .. });
        let Some(backend) = self.backend.as_ref().filter(|_| ready) else {
            return Ok(());
        };
        let begun = backend.install().await;

        if begun.is_err() {
            self.publish(&mut self.lock(), UpdateStatus::Idle);
        }

        begun
    }

    /// Moves to the state `next` gives for the current one, if it gives one.
    fn begin(&self, next: impl FnOnce(&UpdateStatus) -> Option<UpdateStatus>) -> Option<Step<'_>> {
        let mut status = self.lock();
        let next = next(&status)?;
        let before = status.clone();
        self.publish(&mut status, next);

        Some(Step {
            updates: self,
            before,
            after: None,
        })
    }

    /// Sends while the state is locked, so that events arrive in the order of the changes.
    fn publish(&self, current: &mut UpdateStatus, status: UpdateStatus) {
        *current = status.clone();
        self.events.send(KisaEvent::UpdateStatus(status));
    }

    fn lock(&self) -> MutexGuard<'_, UpdateStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A check or download that is running. However it ends, even by a panic or by being dropped, the
/// state does not stay stuck in it.
struct Step<'a> {
    updates: &'a Updates,
    before: UpdateStatus,
    after: Option<UpdateStatus>,
}

impl Step<'_> {
    fn finish(mut self, status: UpdateStatus) {
        self.after = Some(status);
    }
}

impl Drop for Step<'_> {
    fn drop(&mut self) {
        let status = self.after.take().unwrap_or_else(|| self.before.clone());
        self.updates.publish(&mut self.updates.lock(), status);
    }
}
