use std::sync::atomic::{AtomicUsize, Ordering};

use futures::FutureExt;
use tokio::sync::oneshot;

use super::*;

fn account(id: &str) -> AccountId {
    AccountId::new(id).expect("a valid id")
}

/// Work that runs until stopped, and takes a few turns of the runtime to let go of what it holds.
struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn suspending_waits_until_all_of_the_accounts_work_has_let_go() {
    let supervisor = Supervisor::new(Handle::current());
    let let_go = Arc::new(AtomicUsize::new(0));

    for _ in 0..3 {
        let held = Held(Arc::clone(&let_go));
        supervisor.start(&account("one"), async move {
            let _held = held;
            std::future::pending::<()>().await;
        });
    }
    let running = tokio::spawn({
        let supervisor = Arc::clone(&supervisor);

        async move {
            supervisor
                .run(&account("one"), std::future::pending::<()>())
                .await
        }
    });
    settle().await;

    let _suspension = supervisor.suspend(&account("one")).await;

    assert_eq!(let_go.load(Ordering::SeqCst), 3);
    assert_eq!(running.await.expect("no panic"), Err(WorkEnded::Suspended));
}

#[tokio::test]
async fn suspending_blocks_that_account_only_and_until_every_suspension_is_dropped() {
    let supervisor = Supervisor::new(Handle::current());
    let (one, two) = (account("one"), account("two"));
    let first = supervisor.suspend(&one).await;
    let second = supervisor.suspend(&one).await;

    assert_eq!(
        supervisor.run(&one, async { 1 }).await,
        Err(WorkEnded::Suspended)
    );
    // Stopping would not end this one, so it must not begin.
    assert_eq!(
        supervisor.run_to_end(&one, async { 1 }).await,
        Err(WorkEnded::Suspended)
    );
    assert_eq!(supervisor.run(&two, async { 2 }).await, Ok(2));

    drop(first);
    assert_eq!(
        supervisor.run(&one, async { 1 }).await,
        Err(WorkEnded::Suspended)
    );

    drop(second);
    assert_eq!(supervisor.run(&one, async { 1 }).await, Ok(1));
}

/// Cut short between saving a change and telling the UI of it, the lists would stay wrong.
#[tokio::test]
async fn work_nobody_waits_for_any_more_still_comes_to_its_end() {
    let supervisor = Supervisor::new(Handle::current());
    let ended = Arc::new(AtomicUsize::new(0));
    let one = account("one");
    let mut running = {
        let ended = Arc::clone(&ended);

        Box::pin(supervisor.run(&one, async move {
            tokio::task::yield_now().await;
            ended.fetch_add(1, Ordering::SeqCst);
        }))
    };
    assert!((&mut running).now_or_never().is_none());

    drop(running);
    settle().await;

    assert_eq!(ended.load(Ordering::SeqCst), 1);
}

/// A message half handed to a server may or may not be sent. Disconnecting waits to know.
#[tokio::test]
async fn suspending_waits_for_work_that_must_not_be_cut_short() {
    let supervisor = Supervisor::new(Handle::current());
    let (answer, answered) = oneshot::channel::<()>();
    let sent = Arc::new(AtomicUsize::new(0));
    let one = account("one");
    let sending = {
        let sent = Arc::clone(&sent);

        supervisor.run_to_end(&one, async move {
            answered.await.expect("the server answers");
            sent.fetch_add(1, Ordering::SeqCst);
        })
    };
    let mut sending = Box::pin(sending);
    assert!((&mut sending).now_or_never().is_none());
    // Not even the one who asked can take it back.
    drop(sending);

    let mut suspending = Box::pin(supervisor.suspend(&one));
    settle().await;
    assert!((&mut suspending).now_or_never().is_none());

    answer.send(()).expect("the work still runs");
    let _suspension = suspending.await;
    assert_eq!(sent.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_panic_ends_only_its_own_work() {
    let supervisor = Supervisor::new(Handle::current());
    let one = account("one");

    let ended = supervisor
        .run(&one, async { panic!("a defect") })
        .await
        .map(|(): ()| ());

    assert_eq!(ended, Err(WorkEnded::Panicked));
    assert!(supervisor.active_accounts().is_empty());
    assert_eq!(supervisor.run(&one, async { 1 }).await, Ok(1));
}
