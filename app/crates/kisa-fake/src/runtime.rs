//! How calls run: held, delayed, failed or answered, on whichever executor the caller gave.
//!
//! One rule matters throughout: nothing that belongs to the caller, neither an event sink nor a
//! completion nor the shell, runs while the world is locked, because a completion may call the
//! service again.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kisa_contracts::{EpochMs, EventSink, KisaEvent, ShellPort, Subscription, UserError};

use crate::clock::to_millis;
use crate::method::Method;
use crate::world::FakeWorld;

pub type Job = Box<dyn FnOnce() + Send>;

/// Where the fake's calls and timers run.
pub trait FakeExecutor: Send + Sync {
    /// Runs one call. Calls must start in the order given.
    fn run(&self, job: Job);

    /// Runs `job` after `delay` of real time. An executor that ignores it leaves waiting work to
    /// [`advance`](crate::FakeKisaService::advance).
    fn run_after(&self, delay: Duration, job: Job);
}

/// Answers every call before it returns and lets time pass only when a test advances it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Immediate;

impl FakeExecutor for Immediate {
    fn run(&self, job: Job) {
        job();
    }

    fn run_after(&self, _delay: Duration, _job: Job) {}
}

/// A call the fake received. `request` names ids and flags, never message content, file names or
/// search text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub method: Method,
    pub request: String,
}

/// What a call does once its turn comes. It is given the failure to answer, if a test asked for
/// one, because a held send fails only when its message leaves.
pub(crate) type Work = Box<dyn FnOnce(&mut FakeWorld, Option<UserError>) + Send>;

/// Work the world does by itself when a time comes, such as sending a held message.
pub(crate) type WorldTimer = Box<dyn FnOnce(&mut FakeWorld) + Send>;

/// An answer to a caller, or a request to the shell when there is one.
pub(crate) type Afterwards = Box<dyn FnOnce(Option<&dyn ShellPort>) + Send>;

/// What the world's changes ask to happen once it is unlocked: events first, then the rest in
/// order.
#[derive(Default)]
pub(crate) struct Outbox {
    pub events: Vec<KisaEvent>,
    pub after: Vec<Afterwards>,
    pub timers: Vec<(EpochMs, WorldTimer)>,
}

enum Waiting {
    Call(Method, Work),
    World(WorldTimer),
}

struct Timer {
    id: u64,
    due: EpochMs,
    waiting: Waiting,
}

#[derive(Default)]
struct Controls {
    calls: Vec<Call>,
    held: HashSet<Method>,
    waiting: Vec<(Method, Work)>,
    delays: HashMap<Method, Duration>,
    failures: Vec<(Method, UserError)>,
    broken: HashMap<Method, UserError>,
}

impl Controls {
    fn failure_for(&mut self, method: Method) -> Option<UserError> {
        let once = self
            .failures
            .iter()
            .position(|(failing, _)| *failing == method)
            .map(|index| self.failures.remove(index).1);

        once.or_else(|| self.broken.get(&method).cloned())
    }
}

struct State {
    world: FakeWorld,
    controls: Controls,
    timers: Vec<Timer>,
    next_timer: u64,
}

type Sinks = Arc<Mutex<Vec<(u64, Arc<dyn EventSink>)>>>;

pub(crate) struct Runtime {
    state: Mutex<State>,
    sinks: Sinks,
    /// Held from a change until its events are sent, so events keep the order of the changes.
    delivery: Mutex<()>,
    executor: Arc<dyn FakeExecutor>,
    shell: Option<Arc<dyn ShellPort>>,
}

/// A panic in one test's callback must not hide behind a poisoned lock in the next call.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Runtime {
    pub fn new(
        world: FakeWorld,
        executor: Arc<dyn FakeExecutor>,
        shell: Option<Arc<dyn ShellPort>>,
    ) -> Arc<Self> {
        let runtime = Arc::new(Self {
            state: Mutex::new(State {
                world,
                controls: Controls::default(),
                timers: Vec::new(),
                next_timer: 0,
            }),
            sinks: Sinks::default(),
            delivery: Mutex::new(()),
            executor,
            shell,
        });
        // The world may start with work that waits, such as a scheduled message.
        runtime.change(|_| {});
        runtime
    }

    pub fn subscribe(&self, sink: Arc<dyn EventSink>) -> Subscription {
        let mut sinks = lock(&self.sinks);
        let id = sinks.last().map_or(0, |(last, _)| last + 1);
        sinks.push((id, sink));

        let registered = Arc::clone(&self.sinks);
        Subscription::new(move || lock(&registered).retain(|(other, _)| *other != id))
    }

    /// Takes a call: logs it, then runs it now, later or when released.
    pub fn call(self: &Arc<Self>, method: Method, request: String, work: Work) {
        let mut state = lock(&self.state);
        state.controls.calls.push(Call { method, request });

        if state.controls.held.contains(&method) {
            state.controls.waiting.push((method, work));
            return;
        }

        drop(state);
        self.start(method, work);
    }

    fn start(self: &Arc<Self>, method: Method, work: Work) {
        let mut state = lock(&self.state);

        if let Some(delay) = state.controls.delays.get(&method).copied() {
            let due = state.world.now().saturating_add(to_millis(delay));
            let armed = state.arm(due, Waiting::Call(method, work));
            drop(state);
            self.wake_after(&[armed]);
            return;
        }

        drop(state);
        let runtime = Arc::clone(self);
        self.executor
            .run(Box::new(move || runtime.answer(method, work)));
    }

    fn answer(self: &Arc<Self>, method: Method, work: Work) {
        self.with_state(|state| {
            let failure = state.controls.failure_for(method);
            work(&mut state.world, failure);
        });
    }

    /// Changes the world outside any call, sending what that causes.
    pub fn change<R>(self: &Arc<Self>, change: impl FnOnce(&mut FakeWorld) -> R) -> R {
        self.with_state(|state| change(&mut state.world))
    }

    /// Reads the world without causing anything.
    pub fn read<R>(&self, read: impl FnOnce(&FakeWorld) -> R) -> R {
        read(&lock(&self.state).world)
    }

    fn with_state<R>(self: &Arc<Self>, change: impl FnOnce(&mut State) -> R) -> R {
        let delivery = lock(&self.delivery);
        let mut state = lock(&self.state);
        let result = change(&mut state);
        let Outbox {
            events,
            mut after,
            timers,
        } = state.world.take_outbox();

        if events.iter().any(changes_unread) {
            let count = state.world.unread_badge();
            after.push(Box::new(move |shell| {
                if let Some(shell) = shell {
                    shell.set_unread_badge(count);
                }
            }));
        }

        let armed: Vec<_> = timers
            .into_iter()
            .map(|(due, timer)| state.arm(due, Waiting::World(timer)))
            .collect();
        drop(state);

        for event in events {
            self.send(&event);
        }

        drop(delivery);

        for step in after {
            step(self.shell.as_deref());
        }

        self.wake_after(&armed);
        result
    }

    fn send(&self, event: &KisaEvent) {
        let sinks: Vec<_> = lock(&self.sinks)
            .iter()
            .map(|(_, sink)| Arc::clone(sink))
            .collect();

        for sink in sinks {
            sink.send(event.clone());
        }
    }

    // ------------------------------------------------------------ Time

    fn wake_after(self: &Arc<Self>, armed: &[(u64, Duration)]) {
        for (id, delay) in armed {
            let runtime = Arc::clone(self);
            let id = *id;
            self.executor
                .run_after(*delay, Box::new(move || runtime.fire(id)));
        }
    }

    /// The executor's timer ended. The clock catches up with what was waited for.
    fn fire(self: &Arc<Self>, id: u64) {
        let mut state = lock(&self.state);
        let Some(index) = state.timers.iter().position(|timer| timer.id == id) else {
            return;
        };
        let timer = state.timers.remove(index);
        state.world.clock.advance_to(timer.due);
        drop(state);
        self.run_timer(timer);
    }

    /// Lets time pass, running what becomes due on the way, in order.
    pub fn advance(self: &Arc<Self>, by: Duration) {
        let until = self.read(FakeWorld::now).saturating_add(to_millis(by));

        while let Some(timer) = self.take_due(until) {
            self.run_timer(timer);
        }

        lock(&self.state).world.clock.advance_to(until);
    }

    fn take_due(&self, until: EpochMs) -> Option<Timer> {
        let mut state = lock(&self.state);
        let index = state
            .timers
            .iter()
            .enumerate()
            .filter(|(_, timer)| timer.due <= until)
            .min_by_key(|(_, timer)| (timer.due, timer.id))
            .map(|(index, _)| index)?;
        let timer = state.timers.remove(index);
        state.world.clock.advance_to(timer.due);
        Some(timer)
    }

    fn run_timer(self: &Arc<Self>, timer: Timer) {
        match timer.waiting {
            Waiting::Call(method, work) => self.answer(method, work),
            Waiting::World(job) => self.change(job),
        }
    }

    // ------------------------------------------------------------ Test controls

    pub fn hold(&self, method: Method) {
        lock(&self.state).controls.held.insert(method);
    }

    /// Lets held calls through, all of them or one method's, in the order they came.
    pub fn release(self: &Arc<Self>, method: Option<Method>) {
        let mut state = lock(&self.state);
        let is_released = |held: Method| method.is_none_or(|method| method == held);
        state.controls.held.retain(|held| !is_released(*held));
        let (released, still_held): (Vec<_>, Vec<_>) = state
            .controls
            .waiting
            .drain(..)
            .partition(|(held, _)| is_released(*held));
        state.controls.waiting = still_held;
        drop(state);

        for (method, work) in released {
            self.start(method, work);
        }
    }

    pub fn delay(&self, method: Method, delay: Duration) {
        lock(&self.state).controls.delays.insert(method, delay);
    }

    pub fn fail_next(&self, method: Method, error: UserError) {
        assert!(method.can_fail(), "{} cannot fail", method.as_str());
        lock(&self.state).controls.failures.push((method, error));
    }

    pub fn fail_until_restored(&self, method: Method, error: UserError) {
        assert!(method.can_fail(), "{} cannot fail", method.as_str());
        lock(&self.state).controls.broken.insert(method, error);
    }

    /// Ends every delay and lasting failure.
    pub fn restore(&self) {
        let mut state = lock(&self.state);
        state.controls.broken.clear();
        state.controls.delays.clear();
    }

    pub fn calls(&self) -> Vec<Call> {
        lock(&self.state).controls.calls.clone()
    }

    pub fn clear_calls(&self) {
        lock(&self.state).controls.calls.clear();
    }
}

/// Whether an event can go with another number on the app's icon.
fn changes_unread(event: &KisaEvent) -> bool {
    matches!(
        event,
        KisaEvent::ThreadListUpdated { .. } | KisaEvent::AccountsChanged(_)
    )
}

impl State {
    fn arm(&mut self, due: EpochMs, waiting: Waiting) -> (u64, Duration) {
        let id = self.next_timer;
        self.next_timer += 1;
        self.timers.push(Timer { id, due, waiting });
        let delay = (due - self.world.now()).max(0);

        (id, Duration::from_millis(delay.unsigned_abs()))
    }
}
