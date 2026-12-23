//! One account's background loop: when it works, when it waits, and what ends a wait.

use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::FutureExt;
use kisa_contracts::{EpochMs, IndexStatus};
use kisa_db::Clock;
use kisa_mail::{Fut, MailError};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::error::EngineError;

/// What the loop is doing. It is the only record of that: whatever the UI is told of an account's
/// syncing is derived from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Stopped,
    /// The catch-up pass of a cycle.
    Syncing,
    /// The rest of the cycle.
    Indexing,
    Idle {
        until: EpochMs,
    },
    /// Until the user signs in again or asks to sync.
    NeedsSignIn,
    Retrying {
        attempt: usize,
        /// The server said when to come back, so nothing cuts the wait short.
        server_delay: bool,
        until: EpochMs,
    },
}

/// Who asks for a sync, the stronger the later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SyncSource {
    /// Kisa itself: a window gained focus, a message was sent, a change failed.
    Automatic,
    /// The user. This also tries a refused sign-in again.
    User,
    AccountConnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CycleOutcome {
    AccountMissing,
    Done { more_work: bool },
    Failed { retry_after: Option<Duration> },
    MailHidden,
    SignInRefused,
}

impl From<EngineError> for CycleOutcome {
    fn from(failure: EngineError) -> Self {
        match failure {
            EngineError::NotConnected => Self::AccountMissing,
            EngineError::Mail(MailError::Auth { .. }) => Self::SignInRefused,
            EngineError::Mail(MailError::Hidden { .. }) => Self::MailHidden,
            EngineError::Mail(MailError::Throttled { retry_after, .. }) => {
                Self::Failed { retry_after }
            }
            _ => Self::Failed { retry_after: None },
        }
    }
}

/// How a wait on the server ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WatchEnd {
    /// There is news, or the wait ran its length: time for a cycle.
    Sync,
    /// The server cannot be waited on. The loop polls it.
    Unavailable,
}

/// What a loop works through. One account's, so that the loop itself knows nothing of mail.
pub(crate) trait Duties: Send + Sync {
    /// One cycle. It reports how its catch-up pass ended as soon as it has, and works on.
    fn cycle<'a>(&'a self, pass_ended: PassEnded<'a>) -> Fut<'a, CycleOutcome>;

    /// Waits on the server until it has news. Cancelling `stop` asks the wait to end with its
    /// connection ready for the next cycle.
    fn watch(&self, stop: CancellationToken) -> Fut<'_, Result<WatchEnd, EngineError>>;

    /// The phase or the index status may have changed. Must not block.
    fn phase_changed(&self);
}

pub(crate) struct PassEnded<'a> {
    duties: &'a dyn Duties,
    worker: &'a Worker,
}

impl PassEnded<'_> {
    /// `caught_up` is whether the pass worked.
    pub fn report(self, caught_up: bool) {
        self.worker.pass_ended(self.duties, caught_up);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pacing {
    /// Between cycles, for an account whose server cannot be waited on.
    pub poll: Duration,
    /// After each failure in a row; the last one repeats.
    pub retries: &'static [Duration],
    /// Cycles that news starts begin at least this far apart, so a server that reports news on
    /// every wait cannot keep an account syncing.
    pub news: Duration,
}

/// What keeps an account from catching up. Apart from the phase, because it lasts through the
/// retries and ends only when a catch-up pass works: a status that cleared for each retry would
/// make every view of indexing blink.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trouble {
    Hidden,
    SignIn,
    /// Said only once the retries reach their last step.
    Unreachable,
}

struct State {
    has_caught_up_this_cycle: bool,
    failures: usize,
    /// The strongest request since the running cycle began. It earns one more cycle.
    pending: Option<SyncSource>,
    phase: Phase,
    trouble: Option<Trouble>,
    /// Ends the wait now running.
    wake: Option<CancellationToken>,
}

pub(crate) struct Worker {
    clock: Clock,
    pacing: Pacing,
    /// Told when the computer has slept.
    slept: watch::Sender<()>,
    state: Mutex<State>,
}

/// What follows a cycle.
enum Next {
    End,
    Cycle,
    Wait {
        phase: Phase,
        wake: CancellationToken,
    },
}

impl Worker {
    pub fn new(clock: Clock, pacing: Pacing) -> Self {
        Self {
            clock,
            pacing,
            slept: watch::Sender::new(()),
            state: Mutex::new(State {
                failures: 0,
                has_caught_up_this_cycle: false,
                pending: None,
                phase: Phase::Stopped,
                trouble: None,
                wake: None,
            }),
        }
    }

    pub fn phase(&self) -> Phase {
        self.state().phase
    }

    /// The index status that takes the place of the one the account's counts give.
    pub fn index_status(&self) -> Option<IndexStatus> {
        self.state().trouble.map(|trouble| match trouble {
            Trouble::Hidden => IndexStatus::Hidden,
            Trouble::SignIn => IndexStatus::Paused,
            Trouble::Unreachable => IndexStatus::Failed,
        })
    }

    /// Ends the wait, unless the phase says otherwise. During a cycle the request is remembered.
    pub fn request_sync(&self, source: SyncSource) {
        let mut state = self.state();
        let ends_wait = match state.phase {
            Phase::Idle { .. } => true,
            Phase::Retrying { server_delay, .. } => !server_delay,
            Phase::NeedsSignIn => source != SyncSource::Automatic,
            Phase::Stopped | Phase::Syncing | Phase::Indexing => false,
        };

        match &state.wake {
            Some(wake) if ends_wait => wake.cancel(),
            _ => state.pending = state.pending.max(Some(source)),
        }
    }

    /// Measures the wait now running against the clock again. Tokio's own clock stands still while
    /// a Mac sleeps, so a wait begun before would otherwise last as much longer.
    pub fn restart_wait(&self) {
        self.slept.send_replace(());
    }

    /// Runs until the account is gone. Dropping this ends the loop wherever it is, and either way
    /// it leaves the phase at `Stopped`.
    pub async fn run(&self, duties: &dyn Duties) {
        let _ending = Ending {
            duties,
            worker: self,
        };
        let mut last_news_cycle_at = None;

        loop {
            self.begin_cycle(duties);
            let pass_ended = PassEnded {
                duties,
                worker: self,
            };
            // A cycle that panics is one that failed. It must not take the loop with it.
            let outcome = AssertUnwindSafe(duties.cycle(pass_ended))
                .catch_unwind()
                .await
                .unwrap_or(CycleOutcome::Failed { retry_after: None });

            match self.after_cycle(outcome) {
                Next::End => return,
                Next::Cycle => {}
                Next::Wait { phase, wake } => {
                    duties.phase_changed();
                    self.wait(duties, phase, &wake, &mut last_news_cycle_at)
                        .await;
                }
            }
        }
    }

    fn begin_cycle(&self, duties: &dyn Duties) {
        {
            let mut state = self.state();
            state.has_caught_up_this_cycle = false;
            state.pending = None;
            state.phase = Phase::Syncing;
            state.wake = None;
        }
        duties.phase_changed();
    }

    fn pass_ended(&self, duties: &dyn Duties, caught_up: bool) {
        {
            let mut state = self.state();

            if !caught_up || state.phase != Phase::Syncing {
                return;
            }

            state.has_caught_up_this_cycle = true;
            state.phase = Phase::Indexing;
            state.trouble = None;
        }
        duties.phase_changed();
    }

    /// Decides what follows and arms the wait under one lock: a request that came in between would
    /// be too late to count as pending and too early to end the wait.
    fn after_cycle(&self, outcome: CycleOutcome) -> Next {
        let now = (self.clock)();
        let mut state = self.state();

        let phase = match outcome {
            CycleOutcome::AccountMissing => return Next::End,
            CycleOutcome::Done { more_work } => {
                state.failures = 0;

                if more_work || state.pending.is_some() {
                    return Next::Cycle;
                }

                Phase::Idle {
                    until: now + to_ms(self.pacing.poll),
                }
            }
            CycleOutcome::SignInRefused => {
                state.trouble = Some(Trouble::SignIn);

                // The new sign-in can arrive while the cycle that used the old one still runs.
                if state.pending > Some(SyncSource::Automatic) {
                    return Next::Cycle;
                }

                Phase::NeedsSignIn
            }
            CycleOutcome::MailHidden => {
                state.failures += 1;
                // Known at once, and never called unreachable however long it lasts, which would
                // send the user to check a connection that works.
                state.trouble = Some(Trouble::Hidden);

                match self.retry(&state, None, now) {
                    Some(phase) => phase,
                    None => return Next::Cycle,
                }
            }
            CycleOutcome::Failed { retry_after } => {
                state.failures += 1;

                if !state.has_caught_up_this_cycle && state.failures >= self.pacing.retries.len() {
                    state.trouble = Some(Trouble::Unreachable);
                }

                match self.retry(&state, retry_after, now) {
                    Some(phase) => phase,
                    None => return Next::Cycle,
                }
            }
        };

        let wake = CancellationToken::new();
        state.phase = phase;
        state.wake = Some(wake.clone());

        Next::Wait { phase, wake }
    }

    /// The wait before trying again; `None` when a request already asks to.
    fn retry(&self, state: &State, retry_after: Option<Duration>, now: EpochMs) -> Option<Phase> {
        if let Some(delay) = retry_after {
            return Some(Phase::Retrying {
                attempt: state.failures,
                server_delay: true,
                until: now + to_ms(delay),
            });
        }

        if state.pending.is_some() {
            return None;
        }

        let step = state.failures.min(self.pacing.retries.len());
        let delay = step
            .checked_sub(1)
            .and_then(|step| self.pacing.retries.get(step))
            .copied()
            .unwrap_or(self.pacing.poll);

        Some(Phase::Retrying {
            attempt: state.failures,
            server_delay: false,
            until: now + to_ms(delay),
        })
    }

    /// An idle loop waits on the server where it can, and polls it where it cannot. A wait on the
    /// server that failed counts as that too, so that a server which keeps failing it is polled
    /// rather than hammered.
    ///
    /// `wake` is what asks the wait on the server to stop. The two are never raced: losing a race
    /// would drop the wait's connection, when all a sync needs is for the wait to finish.
    async fn wait(
        &self,
        duties: &dyn Duties,
        phase: Phase,
        wake: &CancellationToken,
        last_news_cycle_at: &mut Option<EpochMs>,
    ) {
        let until = match phase {
            Phase::NeedsSignIn => return wake.cancelled().await,
            Phase::Retrying { until, .. } => return self.sleep_until(until, wake).await,
            Phase::Idle { until } => until,
            Phase::Stopped | Phase::Syncing | Phase::Indexing => return,
        };

        let watched = AssertUnwindSafe(duties.watch(wake.clone()))
            .catch_unwind()
            .await;

        if wake.is_cancelled() {
            return;
        }

        if !matches!(watched, Ok(Ok(WatchEnd::Sync))) {
            return self.sleep_until(until, wake).await;
        }

        let now = (self.clock)();
        let spacing = to_ms(self.pacing.news);
        // Never further off than the spacing itself, should the clock have been set back.
        let starts_at =
            last_news_cycle_at.map_or(now, |last| (last + spacing).clamp(now, now + spacing));
        *last_news_cycle_at = Some(starts_at);
        self.sleep_until(starts_at, wake).await;
    }

    async fn sleep_until(&self, until: EpochMs, wake: &CancellationToken) {
        // Subscribed before the clock is read, so that no sleep of the computer falls in between.
        let mut slept = self.slept.subscribe();
        // The clock may be set back during the wait, which must not make it longer.
        let longest = (until - (self.clock)()).max(0);

        loop {
            let left = (until - (self.clock)()).clamp(0, longest);

            if left == 0 {
                return;
            }

            tokio::select! {
                biased;
                () = wake.cancelled() => return,
                _ = slept.changed() => {}
                () = tokio::time::sleep(Duration::from_millis(left.unsigned_abs())) => return,
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Marks a loop as stopped once whatever it was doing has been let go.
struct Ending<'a> {
    duties: &'a dyn Duties,
    worker: &'a Worker,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        {
            let mut state = self.worker.state();
            state.phase = Phase::Stopped;
            state.wake = None;
        }
        self.duties.phase_changed();
    }
}

fn to_ms(duration: Duration) -> EpochMs {
    EpochMs::try_from(duration.as_millis()).unwrap_or(EpochMs::MAX / 2)
}

#[cfg(test)]
mod tests;
