//! The loop, with cycles and waits that a test ends by hand and a clock it moves.

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kisa_contracts::{AccountId, IndexStatus};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, advance};

use super::*;

const POLL: Duration = Duration::from_secs(120);
const SPACING: Duration = Duration::from_secs(5);
const RETRIES: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
const MS: Duration = Duration::from_millis(1);

const DONE: CycleOutcome = CycleOutcome::Done { more_work: false };
const FAILED: CycleOutcome = CycleOutcome::Failed { retry_after: None };

enum Step {
    Finish(CycleOutcome),
    Panic,
    PassEnded(bool),
}

/// A cycle the loop has started; the test says how it goes.
struct StartedCycle(mpsc::UnboundedSender<Step>);

impl StartedCycle {
    fn finish(&self, outcome: CycleOutcome) {
        self.0.send(Step::Finish(outcome)).expect("the cycle runs");
    }

    fn pass_ended(&self, caught_up: bool) {
        self.0
            .send(Step::PassEnded(caught_up))
            .expect("the cycle runs");
    }
}

/// A wait on the server the loop has started; the test says how it ends.
struct StartedWatch {
    end: oneshot::Sender<Result<WatchEnd, EngineError>>,
    stop: CancellationToken,
}

impl StartedWatch {
    fn finish(self, ended: Result<WatchEnd, EngineError>) {
        self.end.send(ended).expect("the wait runs");
    }
}

struct FakeDuties {
    cycles: mpsc::UnboundedSender<StartedCycle>,
    /// What happened when the loop ended, in order.
    ending: Arc<Mutex<Vec<&'static str>>>,
    is_watched: bool,
    phases: mpsc::UnboundedSender<Phase>,
    started_cycles: Arc<AtomicUsize>,
    started_watches: Arc<AtomicUsize>,
    watches: mpsc::UnboundedSender<StartedWatch>,
    worker: Arc<Worker>,
}

/// Records a wait that is dropped before it ends.
struct Dropped(Arc<Mutex<Vec<&'static str>>>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.lock().expect("no panic").push("wait dropped");
    }
}

impl Duties for FakeDuties {
    fn cycle<'a>(&'a self, pass_ended: PassEnded<'a>) -> Fut<'a, CycleOutcome> {
        Box::pin(async move {
            let (steps, mut next) = mpsc::unbounded_channel();
            let mut pass_ended = Some(pass_ended);
            self.started_cycles.fetch_add(1, Ordering::SeqCst);
            let _ = self.cycles.send(StartedCycle(steps));

            loop {
                match next.recv().await {
                    Some(Step::Finish(outcome)) => return outcome,
                    Some(Step::Panic) => panic!("the cycle fails outright"),
                    Some(Step::PassEnded(caught_up)) => {
                        pass_ended.take().expect("one report").report(caught_up);
                    }
                    None => std::future::pending().await,
                }
            }
        })
    }

    fn watch(&self, stop: CancellationToken) -> Fut<'_, Result<WatchEnd, EngineError>> {
        Box::pin(async move {
            if !self.is_watched {
                return Ok(WatchEnd::Unavailable);
            }

            let (end, ended) = oneshot::channel();
            self.started_watches.fetch_add(1, Ordering::SeqCst);
            let _ = self.watches.send(StartedWatch { end, stop });
            let dropped = Dropped(Arc::clone(&self.ending));
            let ended = ended.await.expect("the test ends each wait");
            std::mem::forget(dropped);

            ended
        })
    }

    fn phase_changed(&self) {
        let phase = self.worker.phase();

        if phase == Phase::Stopped {
            self.ending.lock().expect("no panic").push("stopped");
        }

        let _ = self.phases.send(phase);
    }
}

struct Harness {
    cycles: AsyncMutex<mpsc::UnboundedReceiver<StartedCycle>>,
    ending: Arc<Mutex<Vec<&'static str>>>,
    phases: AsyncMutex<mpsc::UnboundedReceiver<Phase>>,
    running: JoinHandle<()>,
    /// How much further the wall clock is than Tokio's: time slept through.
    slept_ms: Arc<AtomicI64>,
    started_at: Instant,
    started_cycles: Arc<AtomicUsize>,
    started_watches: Arc<AtomicUsize>,
    watches: AsyncMutex<mpsc::UnboundedReceiver<StartedWatch>>,
    worker: Arc<Worker>,
}

impl Harness {
    fn new(is_watched: bool) -> Self {
        let started_at = Instant::now();
        let slept_ms = Arc::new(AtomicI64::new(0));
        let slept = Arc::clone(&slept_ms);
        let worker = Arc::new(Worker::new(
            Arc::new(move || to_ms(started_at.elapsed()) + slept.load(Ordering::SeqCst)),
            Pacing {
                news: SPACING,
                poll: POLL,
                retries: &RETRIES,
            },
        ));
        let (cycles_in, cycles) = mpsc::unbounded_channel();
        let (watches_in, watches) = mpsc::unbounded_channel();
        let (phases_in, phases) = mpsc::unbounded_channel();
        let duties = FakeDuties {
            cycles: cycles_in,
            ending: Arc::default(),
            is_watched,
            phases: phases_in,
            started_cycles: Arc::default(),
            started_watches: Arc::default(),
            watches: watches_in,
            worker: Arc::clone(&worker),
        };

        Self {
            cycles: AsyncMutex::new(cycles),
            ending: Arc::clone(&duties.ending),
            phases: AsyncMutex::new(phases),
            slept_ms,
            started_at,
            started_cycles: Arc::clone(&duties.started_cycles),
            started_watches: Arc::clone(&duties.started_watches),
            running: tokio::spawn({
                let worker = Arc::clone(&worker);

                async move { worker.run(&duties).await }
            }),
            watches: AsyncMutex::new(watches),
            worker,
        }
    }

    /// A loop whose first cycle has ended this way, in what follows.
    async fn after(outcome: CycleOutcome, is_watched: bool) -> Self {
        let harness = Self::new(is_watched);
        harness.cycle().await.finish(outcome);

        harness
    }

    async fn cycle(&self) -> StartedCycle {
        self.cycles.lock().await.recv().await.expect("a cycle")
    }

    async fn watch(&self) -> StartedWatch {
        self.watches.lock().await.recv().await.expect("a wait")
    }

    /// Waits until the loop enters a phase like this.
    async fn phase(&self, is_it: impl Fn(Phase) -> bool) -> Phase {
        let mut phases = self.phases.lock().await;

        loop {
            let phase = phases.recv().await.expect("the loop runs");

            if is_it(phase) {
                return phase;
            }
        }
    }

    async fn retrying(&self) -> Phase {
        self.phase(|phase| matches!(phase, Phase::Retrying { .. }))
            .await
    }

    async fn idle(&self) -> Phase {
        self.phase(|phase| matches!(phase, Phase::Idle { .. }))
            .await
    }

    async fn needs_sign_in(&self) {
        self.phase(|phase| phase == Phase::NeedsSignIn).await;
    }

    fn cycles_started(&self) -> usize {
        self.started_cycles.load(Ordering::SeqCst)
    }

    fn watches_started(&self) -> usize {
        self.started_watches.load(Ordering::SeqCst)
    }

    fn elapsed_ms(&self) -> EpochMs {
        to_ms(self.started_at.elapsed())
    }

    async fn stop(&mut self) {
        self.running.abort();
        let _ = (&mut self.running).await;
    }

    /// Fails one cycle for each retry step, and gives the one running after.
    async fn fail_until_last_step(&self, caught_up: bool) -> StartedCycle {
        let mut running = self.cycle().await;

        for delay in RETRIES {
            running.pass_ended(caught_up);
            running.finish(FAILED);
            self.retrying().await;
            pass(delay).await;
            running = self.cycle().await;
        }

        running
    }
}

/// Lets the loop run as far as it can.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

/// Moves time once the loop has begun whatever wait it is about to.
async fn pass(time: Duration) {
    settle().await;
    advance(time).await;
    settle().await;
}

fn retrying(attempt: usize, until: EpochMs) -> Phase {
    Phase::Retrying {
        attempt,
        server_delay: false,
        until,
    }
}

#[tokio::test(start_paused = true)]
async fn syncs_indexes_then_waits_for_the_next_poll() {
    let harness = Harness::new(false);
    let first = harness.cycle().await;
    first.pass_ended(true);
    first.finish(DONE);

    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(harness.phase(|_| true).await);
    }
    assert_eq!(
        seen,
        [
            Phase::Syncing,
            Phase::Indexing,
            Phase::Idle { until: to_ms(POLL) }
        ]
    );

    pass(POLL - MS).await;
    assert_eq!(harness.cycles_started(), 1);
    pass(MS).await;
    assert_eq!(harness.cycles_started(), 2);
}

#[tokio::test(start_paused = true)]
async fn starts_the_next_cycle_at_once_while_work_is_left_or_a_request_waits() {
    let harness = Harness::after(CycleOutcome::Done { more_work: true }, false).await;
    harness.cycle().await.finish(DONE);
    harness.idle().await;

    harness.worker.request_sync(SyncSource::Automatic);
    harness.cycle().await;

    assert_eq!(harness.elapsed_ms(), 0);
}

#[tokio::test(start_paused = true)]
async fn runs_one_more_cycle_for_a_sync_requested_while_a_cycle_is_running() {
    let harness = Harness::new(false);
    let first = harness.cycle().await;
    harness.worker.request_sync(SyncSource::Automatic);
    first.finish(DONE);
    harness.cycle().await.finish(DONE);
    harness.idle().await;
    settle().await;
    assert_eq!(harness.cycles_started(), 2);

    pass(POLL).await;
    assert_eq!(harness.cycles_started(), 3);
}

#[tokio::test(start_paused = true)]
async fn retries_a_failed_cycle_more_slowly_each_time_and_at_once_when_asked() {
    let harness = Harness::after(FAILED, false).await;
    assert_eq!(harness.retrying().await, retrying(1, 5_000));

    pass(RETRIES[0]).await;
    harness.cycle().await.finish(FAILED);
    assert_eq!(harness.retrying().await, retrying(2, 5_000 + 15_000));

    harness.worker.request_sync(SyncSource::Automatic);
    harness.cycle().await.finish(DONE);
    harness.idle().await;
    harness.worker.request_sync(SyncSource::Automatic);
    harness.cycle().await.finish(FAILED);
    assert_eq!(harness.retrying().await, retrying(1, 5_000 + 5_000));
}

#[tokio::test(start_paused = true)]
async fn retries_a_cycle_that_fails_outright_like_any_failed_cycle() {
    let harness = Harness::new(false);
    harness
        .cycle()
        .await
        .0
        .send(Step::Panic)
        .expect("the cycle runs");

    assert_eq!(harness.retrying().await, retrying(1, 5_000));
}

#[tokio::test(start_paused = true)]
async fn waits_out_a_delay_the_server_asked_for_whoever_asks_to_sync() {
    let delay = Duration::from_secs(90);
    let harness = Harness::after(
        CycleOutcome::Failed {
            retry_after: Some(delay),
        },
        false,
    )
    .await;
    harness.retrying().await;

    for source in [
        SyncSource::Automatic,
        SyncSource::User,
        SyncSource::AccountConnected,
    ] {
        harness.worker.request_sync(source);
    }
    harness.worker.restart_wait();

    pass(delay - MS).await;
    assert_eq!(harness.cycles_started(), 1);
    pass(MS).await;
    assert_eq!(harness.cycles_started(), 2);
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_new_sign_in_and_automatic_requests_do_not_retry_the_refused_one() {
    let harness = Harness::after(CycleOutcome::SignInRefused, false).await;
    harness.needs_sign_in().await;

    harness.worker.request_sync(SyncSource::Automatic);
    pass(POLL * 10).await;

    assert_eq!(harness.cycles_started(), 1);
    assert_eq!(harness.worker.phase(), Phase::NeedsSignIn);
}

#[tokio::test(start_paused = true)]
async fn tries_a_refused_sign_in_again_when_the_user_asks_or_signs_in() {
    for source in [SyncSource::User, SyncSource::AccountConnected] {
        let harness = Harness::after(CycleOutcome::SignInRefused, false).await;
        harness.needs_sign_in().await;

        harness.worker.request_sync(source);
        harness.cycle().await;

        assert_eq!(harness.worker.phase(), Phase::Syncing);
    }
}

#[tokio::test(start_paused = true)]
async fn gives_a_sign_in_that_arrived_during_a_refused_cycle_exactly_one_more() {
    let harness = Harness::new(false);
    let first = harness.cycle().await;
    harness.worker.request_sync(SyncSource::AccountConnected);
    first.finish(CycleOutcome::SignInRefused);
    harness.cycle().await.finish(CycleOutcome::SignInRefused);
    harness.needs_sign_in().await;
    settle().await;

    assert_eq!(harness.cycles_started(), 2);
}

#[tokio::test(start_paused = true)]
async fn ends_when_the_account_is_gone() {
    let mut harness = Harness::after(CycleOutcome::AccountMissing, false).await;

    (&mut harness.running).await.expect("it ends by itself");

    assert_eq!(harness.worker.phase(), Phase::Stopped);
}

#[tokio::test(start_paused = true)]
async fn ends_when_dropped_during_any_wait() {
    for outcome in [CycleOutcome::SignInRefused, FAILED, DONE] {
        let mut harness = Harness::after(outcome, false).await;
        settle().await;
        assert_ne!(harness.worker.phase(), Phase::Syncing);

        harness.stop().await;

        assert_eq!(harness.worker.phase(), Phase::Stopped);
        assert_eq!(harness.cycles_started(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn ends_when_dropped_during_a_cycle_without_starting_another() {
    let mut harness = Harness::new(false);
    let _cycle = harness.cycle().await;

    harness.stop().await;
    harness.worker.request_sync(SyncSource::User);
    settle().await;

    // The cycle it cut off is not counted as one that failed.
    assert_eq!(harness.phase(|_| true).await, Phase::Syncing);
    assert_eq!(harness.phase(|_| true).await, Phase::Stopped);
    assert_eq!(harness.cycles_started(), 1);
}

#[tokio::test(start_paused = true)]
async fn waits_on_the_server_instead_of_polling_and_syncs_when_it_has_news() {
    let harness = Harness::after(DONE, true).await;
    let watched = harness.watch().await;

    pass(POLL * 3).await;
    assert_eq!(harness.cycles_started(), 1);

    watched.finish(Ok(WatchEnd::Sync));
    settle().await;
    assert_eq!(harness.cycles_started(), 2);
}

#[tokio::test(start_paused = true)]
async fn polls_when_the_server_cannot_be_waited_on_or_the_wait_failed() {
    for ended in [Ok(WatchEnd::Unavailable), Err(EngineError::Unforeseen)] {
        let harness = Harness::after(DONE, true).await;
        let watched = harness.watch().await;
        pass(Duration::from_secs(90)).await;

        watched.finish(ended);
        pass(POLL - Duration::from_secs(90) - MS).await;
        assert_eq!(harness.cycles_started(), 1);
        pass(MS).await;
        assert_eq!(harness.cycles_started(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn ends_the_wait_for_a_requested_sync_and_starts_the_cycle_once_it_has_ended() {
    let harness = Harness::after(DONE, true).await;
    let watched = harness.watch().await;

    harness.worker.request_sync(SyncSource::Automatic);
    settle().await;
    assert!(watched.stop.is_cancelled());
    assert_eq!(harness.cycles_started(), 1);

    watched.finish(Ok(WatchEnd::Unavailable));
    settle().await;
    assert_eq!(harness.cycles_started(), 2);
}

#[tokio::test(start_paused = true)]
async fn keeps_the_cycles_a_busy_server_asks_for_apart() {
    let harness = Harness::after(DONE, true).await;
    harness.watch().await.finish(Ok(WatchEnd::Sync));
    let second = harness.cycle().await;
    pass(Duration::from_secs(1)).await;
    second.finish(DONE);
    harness.watch().await.finish(Ok(WatchEnd::Sync));

    pass(SPACING - Duration::from_secs(1) - MS).await;
    assert_eq!(harness.cycles_started(), 2);
    pass(MS).await;
    assert_eq!(harness.cycles_started(), 3);

    // After a quiet spell, news is synced at once.
    pass(SPACING).await;
    harness.cycle().await.finish(DONE);
    harness.watch().await.finish(Ok(WatchEnd::Sync));
    settle().await;
    assert_eq!(harness.cycles_started(), 4);
}

#[tokio::test(start_paused = true)]
async fn does_not_wait_on_the_server_while_it_waits_to_retry_or_to_sign_in() {
    let harness = Harness::after(FAILED, true).await;
    harness.retrying().await;
    pass(RETRIES[0]).await;
    harness.cycle().await.finish(CycleOutcome::SignInRefused);
    harness.needs_sign_in().await;
    settle().await;

    assert_eq!(harness.watches_started(), 0);
}

#[tokio::test(start_paused = true)]
async fn drops_the_wait_when_dropped_and_is_stopped_once_it_has_gone() {
    let mut harness = Harness::after(DONE, true).await;
    let watched = harness.watch().await;

    harness.stop().await;

    assert!(!watched.stop.is_cancelled());
    assert_eq!(
        *harness.ending.lock().expect("no panic"),
        ["wait dropped", "stopped"]
    );
}

#[tokio::test(start_paused = true)]
async fn reports_failure_only_once_retries_reach_their_last_step() {
    let harness = Harness::new(false);

    for delay in &RETRIES[..3] {
        harness.cycle().await.finish(FAILED);
        harness.retrying().await;
        assert_eq!(harness.worker.index_status(), None);
        pass(*delay).await;
    }

    harness.cycle().await.finish(FAILED);
    harness.retrying().await;
    assert_eq!(harness.worker.index_status(), Some(IndexStatus::Failed));
}

#[tokio::test(start_paused = true)]
async fn keeps_reporting_failure_through_its_retries_until_a_pass_works() {
    let harness = Harness::new(false);
    let running = harness.fail_until_last_step(false).await;
    assert_eq!(harness.worker.phase(), Phase::Syncing);
    assert_eq!(harness.worker.index_status(), Some(IndexStatus::Failed));

    running.pass_ended(true);
    settle().await;
    assert_eq!(harness.worker.index_status(), None);
}

#[tokio::test(start_paused = true)]
async fn keeps_reporting_a_needed_sign_in_until_a_pass_works() {
    let harness = Harness::after(CycleOutcome::SignInRefused, false).await;
    harness.needs_sign_in().await;
    assert_eq!(harness.worker.index_status(), Some(IndexStatus::Paused));

    harness.worker.request_sync(SyncSource::AccountConnected);
    let second = harness.cycle().await;
    assert_eq!(harness.worker.index_status(), Some(IndexStatus::Paused));

    second.pass_ended(true);
    settle().await;
    assert_eq!(harness.worker.index_status(), None);
}

#[tokio::test(start_paused = true)]
async fn reports_hidden_mail_through_every_retry_until_a_pass_works() {
    let harness = Harness::after(CycleOutcome::MailHidden, false).await;
    harness.retrying().await;
    assert_eq!(harness.worker.index_status(), Some(IndexStatus::Hidden));

    // Past the step at which a failing server is called unreachable.
    for delay in RETRIES {
        pass(delay).await;
        harness.cycle().await.finish(CycleOutcome::MailHidden);
        harness.retrying().await;
        assert_eq!(harness.worker.index_status(), Some(IndexStatus::Hidden));
    }

    harness.worker.request_sync(SyncSource::User);
    harness.cycle().await.pass_ended(true);
    settle().await;
    assert_eq!(harness.worker.index_status(), None);
}

#[tokio::test(start_paused = true)]
async fn backs_off_without_reporting_failure_while_each_cycle_still_catches_up() {
    let harness = Harness::new(false);
    let running = harness.fail_until_last_step(true).await;
    running.pass_ended(true);
    running.finish(FAILED);

    let until = harness.elapsed_ms() + to_ms(RETRIES[3]);
    assert_eq!(harness.retrying().await, retrying(5, until));
    assert_eq!(harness.worker.index_status(), None);
}

/// Tokio's clock stands still while a Mac sleeps, so nothing but `restart_wait` ends a wait that
/// was over long ago.
#[tokio::test(start_paused = true)]
async fn a_wait_that_ran_out_while_the_computer_slept_ends_when_it_wakes() {
    let delay = Duration::from_secs(90);
    let throttled = CycleOutcome::Failed {
        retry_after: Some(delay),
    };
    let harness = Harness::after(throttled, false).await;
    harness.retrying().await;
    settle().await;

    // A short sleep leaves the rest of the server's delay.
    harness.slept_ms.fetch_add(30_000, Ordering::SeqCst);
    harness.worker.restart_wait();
    pass(Duration::from_secs(60) - MS).await;
    assert_eq!(harness.cycles_started(), 1);
    pass(MS).await;
    harness.cycle().await.finish(throttled);
    harness.retrying().await;
    settle().await;

    harness.slept_ms.fetch_add(8 * 3_600_000, Ordering::SeqCst);
    settle().await;
    assert_eq!(harness.cycles_started(), 2);
    harness.worker.restart_wait();
    settle().await;
    assert_eq!(harness.cycles_started(), 3);
}

#[test]
fn tells_what_a_failure_means_for_the_loop() {
    let account_id = AccountId::new("me@example.com").expect("a valid id");
    let outcome = |failure: MailError| CycleOutcome::from(EngineError::Mail(failure));

    assert_eq!(
        outcome(MailError::Hidden {
            account_id: account_id.clone(),
            message: "no mailbox".to_owned()
        }),
        CycleOutcome::MailHidden
    );
    assert_eq!(
        outcome(MailError::Connection {
            account_id: account_id.clone(),
            message: "gone".to_owned()
        }),
        CycleOutcome::Failed { retry_after: None }
    );
    assert_eq!(
        outcome(MailError::Auth {
            account_id: account_id.clone(),
            message: "refused".to_owned()
        }),
        CycleOutcome::SignInRefused
    );
    assert_eq!(
        outcome(MailError::Throttled {
            account_id,
            message: "slow down".to_owned(),
            retry_after: Some(SPACING)
        }),
        CycleOutcome::Failed {
            retry_after: Some(SPACING)
        }
    );
    assert_eq!(
        CycleOutcome::from(EngineError::NotConnected),
        CycleOutcome::AccountMissing
    );
}
