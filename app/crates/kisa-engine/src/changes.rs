//! The user's changes to their mail, saved before the server is asked and carried out in order.
//!
//! What the user did is on disk once [`save_changes`](Engine::save_changes) returns. One task for
//! each account then asks the server for one change after another, and goes on where it was after a
//! lost connection, a crash or a restart. A change leaves the disk only once the server has it or
//! has refused it for good.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::FutureExt;
use futures::future::join_all;
use kisa_contracts::{BulkOperation, KisaEvent, WaitingChange};
use kisa_mail::MailError;
use kisa_mail::ids::{AccountId, ThreadId, user_label_path};
use kisa_mail::mutations::ThreadAction;
use kisa_store::mail_changes::{
    MailChange, NewChange, attempts_of, finish_change, forget_done_changes, give_up_change,
    list_changes, next_change, save_changes,
};
use tokio::sync::{Notify, OwnedMutexGuard, oneshot, watch};
use tokio::task::unconstrained;

use crate::Engine;
use crate::actions::Change;
use crate::duties::PACING;
use crate::error::EngineError;

/// A server that names no pause of its own gets this one.
const PAUSE: Duration = Duration::from_secs(60);
/// How often the server is asked for a change that never ends well. It holds up those after it. Not
/// reaching the server is no attempt.
const MOST_ATTEMPTS: u32 = 20;
/// How often in a row a change is tried when something is wrong here, and not with the connection.
const MOST_FAULTS: u32 = 5;

type Answer = Result<(), EngineError>;

/// Who is told how a change ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// Nobody: it is enough that the change is saved.
    None,
    Waits,
}

/// What an account keeps for its changes beside those on disk.
#[derive(Default)]
pub(crate) struct ChangeQueue {
    askers: Mutex<HashMap<i64, oneshot::Sender<Answer>>>,
    state: watch::Sender<State>,
    /// What the lists last heard.
    told: Mutex<Vec<WaitingChange>>,
    /// Held while the changes on disk, their askers and what the UI was told are brought in line.
    turn: tokio::sync::Mutex<()>,
    /// A change is new.
    added: Notify,
    /// What did not work may work now: there is a connection, or another sign-in.
    wake: Notify,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Nothing is to be done, or not before a while.
    #[default]
    Idle,
    /// A change is being carried out, or can be at once.
    Busy,
    /// Waits for what no further change brings about: a sign-in, or the end of a pause that the server
    /// asked for.
    Blocked,
}

impl ChangeQueue {
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    fn askers(&self) -> MutexGuard<'_, HashMap<i64, oneshot::Sender<Answer>>> {
        self.askers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_attended(&self, id: i64) -> bool {
        self.askers()
            .get(&id)
            .is_some_and(|asker| !asker.is_closed())
    }

    /// Whether anybody heard it.
    fn answer(&self, id: i64, answer: Answer) -> bool {
        let asker = self.askers().remove(&id);

        asker.is_some_and(|asker| asker.send(answer).is_ok())
    }
}

/// When its task ends, nobody is left to answer those who wait. Their changes stay on disk.
struct Attended<'a>(&'a ChangeQueue);

impl Drop for Attended<'_> {
    fn drop(&mut self) {
        self.0.askers().clear();
        self.0.state.send_replace(State::Idle);
    }
}

/// What to do about a change that failed.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    GiveUp,
    /// Sooner if something new gives reason to.
    RetryAfter(Duration),
    /// The server asked for this pause, so nothing cuts it short.
    Pause(Duration),
    /// Only the user or another connection can help.
    Wait,
}

/// What went wrong before and with this failure.
#[derive(Clone, Copy, Debug, Default)]
struct Troubles {
    /// The server was asked for the change this time too, and that was the last time it is.
    is_last: bool,
    /// Failures in a row of any kind, without this one.
    failures: usize,
    /// Failures in a row of this change that were not the connection's, with this one.
    faults: u32,
}

/// Something is wrong here, or with the mail, that may be gone in a moment.
fn is_fault(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::Mail(MailError::MailboxMissing { .. } | MailError::Store { .. })
            | EngineError::Unforeseen
    )
}

/// The troubles when no change is to blame, which nothing is given up for.
fn only(failures: usize) -> Troubles {
    Troubles {
        failures,
        ..Troubles::default()
    }
}

fn next_step(error: &EngineError, troubles: Troubles) -> Next {
    let Troubles {
        is_last,
        failures,
        faults,
    } = troubles;
    let retry = || Next::RetryAfter(PACING.retries[failures.min(PACING.retries.len() - 1)]);

    match error {
        // The server was asked for nothing, and the sync every failure asks for finds the mail again.
        EngineError::NotFoundYet => retry(),
        EngineError::Mail(MailError::Connection { .. }) if !is_last => retry(),
        EngineError::Mail(MailError::Throttled { retry_after, .. }) => {
            Next::Pause(retry_after.unwrap_or(PAUSE))
        }
        EngineError::Mail(MailError::Auth { .. })
        | EngineError::Disconnecting
        | EngineError::NotConnected => Next::Wait,
        // A mailbox that was rebuilt is found again by that sync too.
        _ if is_fault(error) && faults < MOST_FAULTS && !is_last => retry(),
        _ => Next::GiveUp,
    }
}

impl Engine {
    /// Takes the next place in the line in which the user's changes are saved, at once and not when
    /// what is returned is first awaited. That ends when everything ahead is saved, and what it gives
    /// keeps the place until it is dropped.
    ///
    /// Requests run side by side, so without it the later of two could be saved first.
    pub(crate) fn take_place(&self) -> impl Future<Output = OwnedMutexGuard<()>> + Send + use<> {
        // This lock is given in the order it was first asked for. `unconstrained`, or a busy task
        // could be told to come back without having been noted.
        let mut place = Box::pin(unconstrained(Arc::clone(&self.0.line).lock_owned()));
        let at_once = place.as_mut().now_or_never();

        async move {
            match at_once {
                Some(place) => place,
                None => place.await,
            }
        }
    }

    /// Saves one action on groups of an account's conversations, each a change of its own, and
    /// starts on it. What is returned waits for each to end; dropping it stops nothing.
    ///
    /// Call it as part of the account's work, so that nothing is saved for an account being
    /// disconnected.
    pub(crate) async fn save_changes(
        &self,
        account_id: &AccountId,
        groups: Vec<Vec<ThreadId>>,
        change: NewChange,
        asker: Asker,
    ) -> Result<Vec<Ending>, EngineError> {
        let state = self.account_state(account_id);
        let queue = &state.changes;
        let _turn = queue.turn.lock().await;
        let saved = save_changes(self.db(), account_id, groups, change).await?;
        let mut endings = Vec::with_capacity(saved.len());

        let has_taken_back = saved.iter().any(|change| !change.taken_back.is_empty());

        for change in saved {
            for id in change.taken_back {
                queue.answer(id, Ok(()));
            }

            endings.push(match change.id {
                Some(id) if asker == Asker::Waits => {
                    let (answer, ending) = oneshot::channel();
                    queue.askers().insert(id, answer);

                    Ending(Some(ending))
                }
                _ => Ending(None),
            });
        }

        // What somebody waits for is not told, so otherwise nothing changed. It takes reading them all.
        if asker == Asker::None || has_taken_back {
            self.publish_waiting(account_id, queue).await;
        }

        queue.state.send_if_modified(|state| {
            let is_free = *state != State::Blocked;

            if is_free {
                *state = State::Busy;
            }

            is_free
        });
        queue.added.notify_one();

        Ok(endings)
    }

    /// Carries out an account's saved changes, for as long as the account's work goes on.
    pub(crate) async fn carry_out_changes(self, account_id: AccountId) {
        let state = self.account_state(&account_id);
        let queue = &state.changes;
        let _attended = Attended(queue);
        let mut failures = 0;
        // The change that keeps failing for reasons of its own, and how often it did.
        let mut faulty = (0, 0);

        // Those left from before, which no list shows yet.
        {
            let _turn = queue.turn.lock().await;

            if forget_done_changes(self.db(), &account_id).await.is_err() {
                tracing::warn!("changes that are done were not cleared away");
            }

            self.publish_waiting(&account_id, queue).await;
        }

        loop {
            let found = {
                let _turn = queue.turn.lock().await;
                let found = next_change(self.db(), &account_id).await;
                queue.state.send_replace(match found {
                    Ok(Some(_)) => State::Busy,
                    _ => State::Idle,
                });

                found
            };
            let next = match found {
                Ok(None) => {
                    failures = 0;
                    tokio::select! {
                        () = queue.added.notified() => {}
                        () = queue.wake.notified() => {}
                    }
                    continue;
                }
                Ok(Some(change)) => {
                    let ended = self.attempt(&account_id, change.clone()).await;
                    let next = match &ended {
                        Ok(()) => None,
                        Err(error) => {
                            faulty = match faulty {
                                _ if !is_fault(error) => (change.id, 0),
                                (id, faults) if id == change.id => (id, faults + 1),
                                _ => (change.id, 1),
                            };
                            // If that cannot be read, this is not the time to give up either.
                            let attempts = attempts_of(self.db(), change.id)
                                .await
                                .unwrap_or(change.attempts);

                            Some(next_step(
                                error,
                                Troubles {
                                    is_last: attempts > change.attempts
                                        && attempts >= MOST_ATTEMPTS,
                                    failures,
                                    faults: faulty.1,
                                },
                            ))
                        }
                    };

                    match next {
                        Some(next) if next != Next::GiveUp => {
                            tracing::info!("a change to mail waits for its server");
                            next
                        }
                        _ => match self.end(&account_id, queue, change, ended).await {
                            Ok(()) => {
                                failures = 0;
                                continue;
                            }
                            Err(error) => next_step(&error, only(failures)),
                        },
                    }
                }
                Err(error) => next_step(&error.into(), only(failures)),
            };
            queue.state.send_replace(match next {
                Next::Wait | Next::Pause(_) => State::Blocked,
                Next::RetryAfter(_) | Next::GiveUp => State::Idle,
            });

            match next {
                Next::Wait => queue.wake.notified().await,
                Next::Pause(pause) => tokio::time::sleep(pause).await,
                Next::RetryAfter(delay) => {
                    failures += 1;
                    // Ended early by whatever makes another try worthwhile.
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = queue.added.notified() => {}
                        () = queue.wake.notified() => {}
                    }
                }
                Next::GiveUp => failures += 1,
            }
        }
    }

    /// Asks the server once. In a task of its own, so that a panic ends only this.
    async fn attempt(&self, account_id: &AccountId, change: MailChange) -> Answer {
        let id = account_id.clone();

        self.run_account_work(account_id, |engine| async move {
            let account = engine.require_account(&id).await?;
            engine.change(&account, Change::Threads(change)).await?;

            Ok(())
        })
        .await
    }

    /// Forgets a change that is made, or cannot be, and says so.
    async fn end(
        &self,
        account_id: &AccountId,
        queue: &ChangeQueue,
        change: MailChange,
        ended: Answer,
    ) -> Answer {
        let _turn = queue.turn.lock().await;
        let undoing = match &ended {
            Ok(()) => {
                finish_change(self.db(), change.id).await?;

                Vec::new()
            }
            Err(_) => give_up_change(self.db(), account_id, change.id).await?,
        };
        self.publish_waiting(account_id, queue).await;

        let has_failed = ended.is_err();
        let was_heard = queue.answer(change.id, ended);

        // There is nothing to take back, so their Undo is done.
        for id in undoing {
            queue.answer(id, Ok(()));
        }

        if has_failed && !was_heard {
            tracing::warn!("a change to mail could not be made");

            if !change.is_quiet {
                self.send(KisaEvent::MailChangeFailed {
                    account_id: account_id.clone(),
                    operation: to_operation(&change.action),
                    threads: change.thread_ids.len(),
                });
            }
        }

        Ok(())
    }

    /// Tells the lists what to show as done already besides what they asked for themselves. Only
    /// while holding the queue's turn, so that an older state is never sent after a newer one.
    async fn publish_waiting(&self, account_id: &AccountId, queue: &ChangeQueue) {
        let changes: Vec<_> = match list_changes(self.db(), account_id).await {
            Ok(changes) => changes
                .into_iter()
                .filter(|change| !queue.is_attended(change.id))
                .map(to_waiting)
                .collect(),
            Err(error) => {
                tracing::warn!(%error, "the lists do not show changes under way");

                return;
            }
        };
        let mut told = queue.told.lock().unwrap_or_else(PoisonError::into_inner);

        if *told != changes {
            told.clone_from(&changes);
            drop(told);
            self.send(KisaEvent::MailChangesWaiting {
                account_id: account_id.clone(),
                changes,
            });
        }
    }

    /// Tries what waits for a server again, as when there may be a connection again.
    pub(crate) fn retry_changes(&self) {
        let states: Vec<_> = self
            .0
            .accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();

        for state in states {
            state.changes.wake();
        }
    }

    /// Waits until every change that was asked for before is saved. Quitting must wait for this.
    pub async fn changes_saved(&self) {
        drop(self.take_place().await);
    }

    /// Waits until the changes that can be made now are made. The rest is on disk and waits for a server,
    /// or for the next start. For quitting, once they are [saved](Self::changes_saved): stop waiting
    /// after a moment.
    pub async fn finish_changes(&self) {
        self.changes_saved().await;
        let accounts: Vec<_> = self.workers().iter().map(|(id, _)| id.clone()).collect();

        join_all(accounts.iter().map(|account_id| async {
            let mut state = self.account_state(account_id).changes.state.subscribe();
            // It fails when the account is gone, and its changes with it.
            let _ = state.wait_for(|state| *state != State::Busy).await;
        }))
        .await;
    }
}

/// How a saved change ends. `None` when that is of no interest or known already.
pub(crate) struct Ending(Option<oneshot::Receiver<Answer>>);

impl Ending {
    pub async fn wait(self) -> Answer {
        match self.0 {
            Some(ending) => ending.await.unwrap_or(Err(EngineError::Disconnecting)),
            None => Ok(()),
        }
    }
}

fn to_waiting(change: MailChange) -> WaitingChange {
    let label_name = match &change.action {
        ThreadAction::SetLabel { label_id, .. } => Some(
            user_label_path(label_id.as_str())
                .unwrap_or(label_id.as_str())
                .to_owned(),
        ),
        _ => None,
    };

    WaitingChange {
        id: change.id,
        label_name,
        operation: to_operation(&change.action),
        threads: change.thread_ids,
    }
}

fn to_operation(action: &ThreadAction) -> BulkOperation {
    match action {
        ThreadAction::DeleteForever => BulkOperation::DeleteForever,
        ThreadAction::MoveToInbox => BulkOperation::MoveToInbox,
        ThreadAction::MoveToSpam => BulkOperation::MoveToSpam,
        ThreadAction::SetLabel { label_id, applied } => BulkOperation::SetLabel {
            applied: *applied,
            label_id: label_id.clone(),
        },
        ThreadAction::SetRead { read } => BulkOperation::SetReadState { is_unread: !read },
        ThreadAction::Trash => BulkOperation::Trash,
    }
}
