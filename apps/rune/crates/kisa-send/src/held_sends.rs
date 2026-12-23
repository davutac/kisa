//! Messages waiting out the Undo send delay, by account and draft.
//!
//! A held message is ready to go: its attachments were read when it was sent, so it no longer
//! depends on the window. Its saved draft stays put and out of sight until the server has the
//! message, so Undo, a failure, a quit or a crash all leave the draft where the user can find it.
//! Nothing here is stored; after a restart the draft is simply a draft again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use kisa_contracts::{AccountId, CancelOutcome, DraftId, WindowId};
use tokio::time::sleep;
use tokio_util::sync::{CancellationToken, DropGuard};

#[derive(Default)]
pub struct HeldSends {
    held: Mutex<HashMap<DraftKey, Arc<Hold>>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DraftKey {
    pub account_id: AccountId,
    pub draft_id: DraftId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldSend<T> {
    Canceled,
    Sent(T),
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum HoldError<E> {
    #[error("This message is already being sent")]
    AlreadyHeld,
    /// Sending failed. The draft is no longer held and shows again.
    #[error("{0}")]
    Send(E),
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Only the window that sent this message can undo it")]
pub struct NotTheSender;

struct Hold {
    owner: WindowId,
    /// Whoever sets it first decides: the delay running out or a quit says send, Undo says cancel.
    decision: OnceLock<Decision>,
    decided: CancellationToken,
    /// Set once the hold has ended, whichever way, with everything that follows a send.
    done: CancellationToken,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Cancel,
    Send,
}

impl HeldSends {
    /// Whether this draft belongs to a message waiting to be sent, or being sent.
    pub fn is_held(&self, draft: &DraftKey) -> bool {
        self.lock().contains_key(draft)
    }

    /// Waits out the delay, then runs `send`, unless Undo takes the message back first.
    ///
    /// A second send of a draft that is held is refused, so a double press cannot send it twice.
    /// `when_sent` runs once the draft is no longer held but as part of the hold, so a quit waits
    /// for it too: what follows a send, such as deleting its draft, is not left for the next start.
    ///
    /// Dropping the future ends the hold, as when the account is disconnected. Nothing is sent if
    /// the delay had not run out.
    pub async fn hold<T, E>(
        &self,
        draft: DraftKey,
        owner: WindowId,
        delay: Duration,
        send: impl Future<Output = Result<T, E>>,
        when_sent: impl Future<Output = ()>,
    ) -> Result<HeldSend<T>, HoldError<E>> {
        let (hold, visible) = self.begin(draft, owner).ok_or(HoldError::AlreadyHeld)?;

        tokio::select! {
            biased;
            () = hold.entry.decided.cancelled() => {}
            () = sleep(delay) => {
                hold.entry.settle(Decision::Send);
            }
        }

        // Undo and the end of the delay can come together, and only the first of them counts.
        if hold.entry.decision.get() == Some(&Decision::Cancel) {
            return Ok(HeldSend::Canceled);
        }

        let sent = send.await.map_err(HoldError::Send)?;
        drop(visible);
        when_sent.await;

        Ok(HeldSend::Sent(sent))
    }

    /// Takes back a held message, for the window that sent it. It is too late once the delay ran
    /// out or a quit released it: the message is on its way. The hold has ended by the time this
    /// answers that it was canceled, so its draft is visible.
    pub async fn cancel(
        &self,
        draft: &DraftKey,
        owner: WindowId,
    ) -> Result<CancelOutcome, NotTheSender> {
        let Some(hold) = self.lock().get(draft).cloned() else {
            return Ok(CancelOutcome::TooLate);
        };

        if hold.owner != owner {
            return Err(NotTheSender);
        }

        if !hold.settle(Decision::Cancel) {
            return Ok(CancelOutcome::TooLate);
        }

        hold.done.cancelled().await;

        Ok(CancelOutcome::Canceled)
    }

    /// Sends every held message now and waits for them, for quitting: what the user sent should go
    /// out, not wait for the next start.
    pub async fn release_all(&self) {
        let holds: Vec<_> = self.lock().values().cloned().collect();

        for hold in &holds {
            hold.settle(Decision::Send);
        }

        for hold in &holds {
            hold.done.cancelled().await;
        }
    }

    fn begin(&self, draft: DraftKey, owner: WindowId) -> Option<(RunningHold, HeldEntry<'_>)> {
        let mut held = self.lock();

        if held.contains_key(&draft) {
            return None;
        }

        let entry = Arc::new(Hold {
            owner,
            decision: OnceLock::new(),
            decided: CancellationToken::new(),
            done: CancellationToken::new(),
        });
        held.insert(draft.clone(), entry.clone());

        Some((
            RunningHold {
                _done: entry.done.clone().drop_guard(),
                entry,
            },
            HeldEntry { holds: self, draft },
        ))
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<DraftKey, Arc<Hold>>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Hold {
    /// Whether this decided it.
    fn settle(&self, decision: Decision) -> bool {
        let is_first = self.decision.set(decision).is_ok();
        self.decided.cancel();

        is_first
    }
}

/// Reports the hold as done when it ends. It is made before [`HeldEntry`] and so dropped after it:
/// whoever waits for the end finds the draft visible.
struct RunningHold {
    entry: Arc<Hold>,
    _done: DropGuard,
}

/// Keeps the draft out of sight for as long as it lives.
struct HeldEntry<'a> {
    holds: &'a HeldSends,
    draft: DraftKey,
}

impl Drop for HeldEntry<'_> {
    fn drop(&mut self) {
        self.holds.lock().remove(&self.draft);
    }
}
