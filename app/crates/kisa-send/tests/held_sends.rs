use std::convert::Infallible;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kisa_contracts::{AccountId, CancelOutcome, DraftId, WindowId};
use kisa_send::held_sends::{DraftKey, HeldSend, HeldSends, HoldError};
use tokio::sync::Notify;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{Instant, advance, timeout};

const DELAY: Duration = Duration::from_secs(10);
const WINDOW: WindowId = WindowId(1);

type Held = JoinHandle<Result<HeldSend<&'static str>, HoldError<Infallible>>>;

#[derive(Default)]
struct Outbox {
    holds: HeldSends,
    sends: AtomicUsize,
}

impl Outbox {
    fn sends(&self) -> usize {
        self.sends.load(Ordering::SeqCst)
    }
}

/// What a send, and then its cleanup, wait for. `None` is over at once.
#[derive(Default)]
struct Gates {
    sending: Option<Arc<Notify>>,
    cleanup: Option<Arc<Notify>>,
}

fn draft(id: &str) -> DraftKey {
    DraftKey {
        account_id: AccountId::new("ana@example.com").expect("an account id"),
        draft_id: DraftId::new(id).expect("a draft id"),
    }
}

/// Starts holding a message, and lets the hold begin.
async fn hold(outbox: &Arc<Outbox>, id: &str, gates: Gates) -> Held {
    let (outbox, draft) = (outbox.clone(), draft(id));
    let held = tokio::spawn(async move {
        let send = async {
            outbox.sends.fetch_add(1, Ordering::SeqCst);

            if let Some(gate) = gates.sending {
                gate.notified().await;
            }

            Ok("sent")
        };
        let clean_up = async {
            if let Some(gate) = gates.cleanup {
                gate.notified().await;
            }
        };

        outbox
            .holds
            .hold(draft, WINDOW, DELAY, send, clean_up)
            .await
    });
    yield_now().await;

    held
}

#[tokio::test(start_paused = true)]
async fn go_out_once_the_delay_runs_out_and_only_then() {
    let outbox = Arc::new(Outbox::default());
    let held = hold(&outbox, "waits", Gates::default()).await;

    advance(DELAY.saturating_sub(Duration::from_millis(1))).await;
    yield_now().await;
    assert!(outbox.holds.is_held(&draft("waits")));
    assert_eq!(outbox.sends(), 0);

    advance(Duration::from_millis(1)).await;
    assert_eq!(
        held.await.expect("the hold finished"),
        Ok(HeldSend::Sent("sent"))
    );
    assert_eq!(outbox.sends(), 1);
    assert!(!outbox.holds.is_held(&draft("waits")));
}

#[tokio::test(start_paused = true)]
async fn send_nothing_when_undo_comes_in_time() {
    let outbox = Arc::new(Outbox::default());
    let held = hold(&outbox, "undone", Gates::default()).await;

    let undo = outbox.holds.cancel(&draft("undone"), WINDOW).await;
    assert_eq!(undo, Ok(CancelOutcome::Canceled));
    assert!(!outbox.holds.is_held(&draft("undone")));

    assert_eq!(
        held.await.expect("the hold finished"),
        Ok(HeldSend::Canceled)
    );
    advance(DELAY).await;
    assert_eq!(outbox.sends(), 0);
}

#[tokio::test(start_paused = true)]
async fn are_too_late_to_undo_once_they_are_on_their_way() {
    let outbox = Arc::new(Outbox::default());
    let sending = Arc::new(Notify::new());
    let gates = Gates {
        sending: Some(sending.clone()),
        ..Gates::default()
    };
    let held = hold(&outbox, "late", gates).await;
    advance(DELAY).await;
    yield_now().await;
    assert_eq!(outbox.sends(), 1);

    let while_sending = outbox.holds.cancel(&draft("late"), WINDOW).await;
    assert_eq!(while_sending, Ok(CancelOutcome::TooLate));

    sending.notify_one();
    assert_eq!(
        held.await.expect("the hold finished"),
        Ok(HeldSend::Sent("sent"))
    );

    let afterwards = outbox.holds.cancel(&draft("late"), WINDOW).await;
    assert_eq!(afterwards, Ok(CancelOutcome::TooLate));
}

#[tokio::test(start_paused = true)]
async fn can_be_undone_only_from_the_window_that_sent_them() {
    let outbox = Arc::new(Outbox::default());
    let held = hold(&outbox, "other", Gates::default()).await;

    assert!(
        outbox
            .holds
            .cancel(&draft("other"), WindowId(2))
            .await
            .is_err()
    );
    assert_eq!(
        held.await.expect("the hold finished"),
        Ok(HeldSend::Sent("sent"))
    );
}

#[tokio::test(start_paused = true)]
async fn refuse_the_same_draft_a_second_time_while_it_is_held() {
    let outbox = Arc::new(Outbox::default());
    let first = hold(&outbox, "twice", Gates::default()).await;
    let second = hold(&outbox, "twice", Gates::default()).await;

    assert_eq!(
        second.await.expect("the hold finished"),
        Err(HoldError::AlreadyHeld)
    );
    assert!(outbox.holds.is_held(&draft("twice")));
    assert_eq!(
        first.await.expect("the hold finished"),
        Ok(HeldSend::Sent("sent"))
    );
    assert_eq!(outbox.sends(), 1);
}

#[tokio::test(start_paused = true)]
async fn go_out_at_once_when_kisa_quits_and_quitting_waits_for_what_follows() {
    let outbox = Arc::new(Outbox::default());
    let cleanup = Arc::new(Notify::new());
    let gates = Gates {
        cleanup: Some(cleanup.clone()),
        ..Gates::default()
    };
    let first = hold(&outbox, "quit-1", Gates::default()).await;
    let second = hold(&outbox, "quit-2", gates).await;
    let started = Instant::now();

    let mut quit = pin!(outbox.holds.release_all());
    // Far less than the delay, so only the cleanup can be what keeps it.
    assert!(timeout(Duration::from_secs(1), &mut quit).await.is_err());
    assert_eq!(outbox.sends(), 2);
    assert!(!outbox.holds.is_held(&draft("quit-2")));

    cleanup.notify_one();
    quit.await;
    assert!(started.elapsed() < DELAY);
    assert_eq!(
        first.await.expect("the hold finished"),
        Ok(HeldSend::Sent("sent"))
    );
    assert_eq!(
        second.await.expect("the hold finished"),
        Ok(HeldSend::Sent("sent"))
    );
}

#[tokio::test(start_paused = true)]
async fn end_without_sending_when_their_account_is_disconnected() {
    let outbox = Arc::new(Outbox::default());
    let held = hold(&outbox, "gone", Gates::default()).await;

    held.abort();
    assert!(held.await.expect_err("the hold was aborted").is_cancelled());
    assert!(!outbox.holds.is_held(&draft("gone")));

    let undo = outbox.holds.cancel(&draft("gone"), WINDOW).await;
    assert_eq!(undo, Ok(CancelOutcome::TooLate));
    outbox.holds.release_all().await;
    advance(DELAY).await;
    assert_eq!(outbox.sends(), 0);
}
