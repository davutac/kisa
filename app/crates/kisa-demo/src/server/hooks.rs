//! The moments a test can step in at.
//!
//! Hooks run with the server unlocked, so they can change it as another client would.

use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::{Command, Failure, MemoryServer};

type Shared<F> = Arc<Mutex<Box<F>>>;
type Interruption = dyn FnMut(&MemoryServer, &Command) + Send;
type FailureRule = dyn FnMut(&Command) -> Option<Failure> + Send;
type Filter = dyn FnMut(&Command) -> bool + Send;

#[derive(Default)]
pub(super) struct Hooks {
    fails: Option<Shared<FailureRule>>,
    holds: Vec<HeldCommands>,
    interrupts: Option<Shared<Interruption>>,
}

#[derive(Clone)]
struct HeldCommands {
    filter: Shared<Filter>,
    released: CancellationToken,
    waiting: Arc<watch::Sender<usize>>,
}

/// Commands kept from being carried out until this is released or dropped.
#[must_use = "dropping it releases the commands"]
pub struct Hold {
    released: CancellationToken,
    waiting: watch::Receiver<usize>,
}

impl Hold {
    /// Resolves once this many commands have come to wait here.
    pub async fn reached_by(&mut self, count: usize) {
        self.waiting
            .wait_for(|waiting| *waiting >= count)
            .await
            .expect("the server outlives the test that holds it");
    }

    pub fn release(self) {}
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.released.cancel();
    }
}

fn shared<F: ?Sized>(hook: Box<F>) -> Shared<F> {
    Arc::new(Mutex::new(hook))
}

impl MemoryServer {
    /// Called with each command just before the server carries it out: the moment another client's
    /// change lands in the middle of a pass, or between Kisa reading its cache and its command
    /// taking effect. A server has one such hook: this replaces the one before.
    pub fn on_command(&self, hook: impl FnMut(&Self, &Command) + Send + 'static) {
        self.lock().hooks.interrupts = Some(shared(Box::new(hook)));
    }

    /// Called once, with the next command `filter` picks. Replaces what `on_command` set.
    pub fn on_next(
        &self,
        filter: impl Fn(&Command) -> bool + Send + 'static,
        hook: impl FnOnce(&Self) + Send + 'static,
    ) {
        let mut hook = Some(hook);

        self.on_command(move |server, command| {
            if filter(command)
                && let Some(hook) = hook.take()
            {
                hook(server);
            }
        });
    }

    /// Decides for each command whether and how it fails. Replaces the rule before.
    pub fn fail_commands(&self, rule: impl FnMut(&Command) -> Option<Failure> + Send + 'static) {
        self.lock().hooks.fails = Some(shared(Box::new(rule)));
    }

    /// Fails only the next command `filter` picks. Replaces what `fail_commands` set.
    pub fn fail_next(&self, filter: impl Fn(&Command) -> bool + Send + 'static, failure: Failure) {
        let mut failure = Some(failure);

        self.fail_commands(move |command| failure.take_if(|_| filter(command)));
    }

    /// Keeps the commands `filter` picks waiting until the answer is released.
    pub fn hold_commands(&self, filter: impl FnMut(&Command) -> bool + Send + 'static) -> Hold {
        let (sender, waiting) = watch::channel(0);
        let released = CancellationToken::new();
        self.lock().hooks.holds.push(HeldCommands {
            filter: shared(Box::new(filter)),
            released: released.clone(),
            waiting: Arc::new(sender),
        });

        Hold { released, waiting }
    }

    /// Forgets every hook and releases what is held.
    pub fn clear_hooks(&self) {
        let hooks = std::mem::take(&mut self.lock().hooks);

        for held in hooks.holds {
            held.released.cancel();
        }
    }

    /// Runs the hooks for a command about to be carried out, and says how it fails, if it does.
    pub(super) async fn admit(&self, command: &Command) -> Option<Failure> {
        let holds = {
            let hooks = &mut self.lock().hooks;
            hooks.holds.retain(|held| !held.released.is_cancelled());
            hooks.holds.clone()
        };

        for held in holds {
            if run(&held.filter, |filter| filter(command)) {
                held.waiting.send_modify(|waiting| *waiting += 1);
                held.released.cancelled().await;
            }
        }

        let interrupts = self.lock().hooks.interrupts.clone();

        if let Some(hook) = interrupts {
            run(&hook, |hook| hook(self, command));
        }

        // A hook that ends the work around this command, as a disconnect does, takes effect here.
        tokio::task::yield_now().await;

        let fails = self.lock().hooks.fails.clone();

        fails.and_then(|rule| run(&rule, |rule| rule(command)))
    }
}

fn run<F: ?Sized, A>(hook: &Shared<F>, call: impl FnOnce(&mut F) -> A) -> A {
    call(&mut hook.lock().unwrap_or_else(PoisonError::into_inner))
}
