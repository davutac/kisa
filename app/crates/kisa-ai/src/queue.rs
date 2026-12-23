//! New conversations waiting to be categorized.
//!
//! In memory only, one at a time over all accounts. Each conversation is tried once for as long
//! as Kisa runs: a failure is not retried, and a label the user took off again is not put back.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::future::BoxFuture;
use kisa_contracts::{AccountId, ThreadId, ThreadKey};
use tokio_util::sync::CancellationToken;

type Work = dyn Fn(ThreadKey) -> BoxFuture<'static, ()> + Send + Sync;

#[derive(Clone)]
pub(crate) struct Queue(Arc<Shared>);

struct Shared {
    work: Box<Work>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<ThreadKey>,
    /// Everything that was ever added.
    seen: HashSet<ThreadKey>,
    active: Option<Active>,
    has_worker: bool,
    is_stopped: bool,
}

struct Active {
    account_id: AccountId,
    cancel: CancellationToken,
    /// Cancelled once the work is over, however it ended.
    over: CancellationToken,
}

impl Queue {
    /// Cancelling drops the future that `work` gives.
    pub fn new(work: impl Fn(ThreadKey) -> BoxFuture<'static, ()> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            work: Box::new(work),
            state: Mutex::default(),
        }))
    }

    /// Must be called on the async runtime.
    pub fn add(&self, account_id: &AccountId, thread_ids: &[ThreadId]) {
        let mut state = self.state();
        if state.is_stopped {
            return;
        }

        for thread_id in thread_ids {
            let key = ThreadKey {
                account_id: account_id.clone(),
                thread_id: thread_id.clone(),
            };
            if state.seen.insert(key.clone()) {
                state.waiting.push_back(key);
            }
        }

        if !state.has_worker && !state.waiting.is_empty() {
            state.has_worker = true;
            tokio::spawn(self.clone().work_through());
        }
    }

    /// Returns when nothing is running for the account any more.
    pub async fn cancel_account(&self, account_id: &AccountId) {
        let over = {
            let mut state = self.state();
            state.waiting.retain(|key| key.account_id != *account_id);
            cancel(
                state
                    .active
                    .as_ref()
                    .filter(|active| active.account_id == *account_id),
            )
        };
        if let Some(over) = over {
            over.cancelled().await;
        }
    }

    /// Returns when nothing is running any more, and starts nothing again.
    pub async fn stop(&self) {
        let over = {
            let mut state = self.state();
            state.is_stopped = true;
            state.waiting.clear();
            cancel(state.active.as_ref())
        };
        if let Some(over) = over {
            over.cancelled().await;
        }
    }

    async fn work_through(self) {
        while let Some((key, cancel, over)) = self.take_next() {
            let _over = over.drop_guard();
            cancel.run_until_cancelled((self.0.work)(key)).await;
            self.state().active = None;
        }
    }

    fn take_next(&self) -> Option<(ThreadKey, CancellationToken, CancellationToken)> {
        let mut state = self.state();
        let Some(key) = state.waiting.pop_front() else {
            state.has_worker = false;
            return None;
        };
        let (cancel, over) = (CancellationToken::new(), CancellationToken::new());

        state.active = Some(Active {
            account_id: key.account_id.clone(),
            cancel: cancel.clone(),
            over: over.clone(),
        });
        Some((key, cancel, over))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn cancel(active: Option<&Active>) -> Option<CancellationToken> {
    let active = active?;
    active.cancel.cancel();
    Some(active.over.clone())
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;

    const PERSONAL: &str = "personal@example.com";
    const WORK: &str = "work@example.com";

    fn account(address: &str) -> AccountId {
        AccountId::new(address).expect("not empty")
    }

    fn threads(ids: &[&str]) -> Vec<ThreadId> {
        ids.iter()
            .map(|id| ThreadId::new(*id).expect("not empty"))
            .collect()
    }

    /// A queue whose work tells which conversation it got and then never ends by itself.
    fn endless_queue() -> (Queue, mpsc::UnboundedReceiver<String>) {
        let (started, starts) = mpsc::unbounded_channel();
        let queue = Queue::new(move |key| {
            let _ = started.send(format!("{} {}", key.account_id, key.thread_id));
            Box::pin(std::future::pending())
        });
        (queue, starts)
    }

    #[tokio::test]
    async fn disconnecting_an_account_ends_its_work_and_no_other() {
        let (queue, mut starts) = endless_queue();
        queue.add(&account(PERSONAL), &threads(&["1", "2"]));
        queue.add(&account(WORK), &threads(&["1"]));
        assert_eq!(
            starts.recv().await.expect("started"),
            "personal@example.com 1"
        );

        queue.cancel_account(&account(PERSONAL)).await;

        assert_eq!(starts.recv().await.expect("started"), "work@example.com 1");
    }

    #[tokio::test]
    async fn each_conversation_is_tried_once() {
        let (done, mut results) = mpsc::unbounded_channel();
        let queue = Queue::new(move |key| {
            let _ = done.send(key.thread_id.to_string());
            Box::pin(std::future::ready(()))
        });

        queue.add(&account(PERSONAL), &threads(&["1", "1"]));
        assert_eq!(results.recv().await.expect("ran"), "1");
        queue.add(&account(PERSONAL), &threads(&["1", "2"]));
        assert_eq!(results.recv().await.expect("ran"), "2");
    }

    #[tokio::test]
    async fn nothing_starts_after_stopping() {
        let (queue, mut starts) = endless_queue();
        queue.add(&account(PERSONAL), &threads(&["1", "2"]));
        starts.recv().await.expect("started");

        queue.stop().await;
        queue.add(&account(PERSONAL), &threads(&["3"]));
        drop(queue);

        // The queue is gone once its worker is, so this ends only if neither 2 nor 3 started.
        assert_eq!(starts.recv().await, None);
    }
}
