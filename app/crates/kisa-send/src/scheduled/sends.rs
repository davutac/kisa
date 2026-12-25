//! Messages a window sends now, and Undo.
//!
//! They go out as scheduled mail does, so that none is lost if the app quits or crashes. What is
//! only here is the window that waits for the answer: it is told instead of the main window or a
//! notification, and once it cannot be, the message is ordinary scheduled mail.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kisa_contracts::{
    AccountId, CancelOutcome, DraftId, DraftInput, EpochMs, Reply, ScheduledKey, SendResult,
    UndoSendSeconds, UserError, WindowId, fallback,
};
use kisa_store::scheduled::ScheduledError;
use kisa_store::scheduled::sends::{NewSend, begin_send, send_all_now, take_back_send};
use tokio::sync::{oneshot, watch};

use super::validation::to_sendable;
use super::{ScheduledMail, refused};
use crate::outgoing_message::new_message_id;

const ALREADY_SENDING: &str = "This message is already being sent";
const NOT_THE_SENDER: &str = "Only the window that sent this message can undo it";

/// The windows waiting to hear what became of a message, by its draft.
#[derive(Default)]
pub(super) struct Senders {
    waiting: watch::Sender<HashMap<ScheduledKey, Sender>>,
    /// Kisa is quitting, so no Undo delay counts any more.
    is_quitting: AtomicBool,
}

/// One of them.
pub(super) struct Sender {
    answer: oneshot::Sender<Reply<SendResult>>,
    /// The message is on disk, so that Undo finds something to take back.
    is_stored: bool,
    /// The user wants it back, so quitting does not hurry it out.
    is_unwanted: bool,
    window: WindowId,
}

impl Sender {
    pub fn answer(self, result: Reply<SendResult>) {
        // Whoever asked may be gone by now.
        let _ = self.answer.send(result);
    }
}

impl Senders {
    fn add(
        &self,
        key: &ScheduledKey,
        window: WindowId,
    ) -> Option<oneshot::Receiver<Reply<SendResult>>> {
        let (answer, answered) = oneshot::channel();
        let is_added = self.waiting.send_if_modified(|waiting| {
            // A second press must not send it twice.
            if waiting.contains_key(key) {
                return false;
            }

            waiting.insert(
                key.clone(),
                Sender {
                    answer,
                    is_stored: false,
                    is_unwanted: false,
                    window,
                },
            );

            true
        });

        is_added.then_some(answered)
    }

    pub fn take(&self, key: &ScheduledKey) -> Option<Sender> {
        let mut taken = None;
        self.waiting.send_if_modified(|waiting| {
            taken = waiting.remove(key);

            taken.is_some()
        });

        taken
    }

    /// Whether a window still listens for what becomes of the message.
    pub fn is_waiting(&self, key: &ScheduledKey) -> bool {
        self.waiting
            .borrow()
            .get(key)
            .is_some_and(|sender| !sender.answer.is_closed())
    }

    fn note_stored(&self, key: &ScheduledKey) {
        self.waiting.send_if_modified(|waiting| {
            let sender = waiting.get_mut(key);

            sender.is_some_and(|sender| !std::mem::replace(&mut sender.is_stored, true))
        });
    }

    /// Waits until the message is stored, or known not to be.
    async fn stored(&self, key: &ScheduledKey) {
        // It cannot fail while `self` holds the other end.
        let _ = self
            .waiting
            .subscribe()
            .wait_for(|waiting| waiting.get(key).is_none_or(|sender| sender.is_stored))
            .await;
    }

    fn window_of(&self, key: &ScheduledKey) -> Option<WindowId> {
        self.waiting.borrow().get(key).map(|sender| sender.window)
    }

    fn set_unwanted(&self, key: &ScheduledKey, is_unwanted: bool) {
        self.waiting.send_if_modified(|waiting| {
            if let Some(sender) = waiting.get_mut(key) {
                sender.is_unwanted = is_unwanted;
            }

            // Nobody waits for this.
            false
        });
    }

    /// Those the user wants back, by their drafts.
    pub fn unwanted(&self) -> Vec<DraftId> {
        self.waiting
            .borrow()
            .iter()
            .filter(|(_, sender)| sender.is_unwanted)
            .map(|(key, _)| key.draft_id.clone())
            .collect()
    }

    /// Nothing of the account goes out any more.
    pub fn forget_account(&self, account_id: &AccountId) {
        let keys: Vec<_> = self
            .waiting
            .borrow()
            .keys()
            .filter(|key| key.account_id == *account_id)
            .cloned()
            .collect();

        for sender in keys.iter().filter_map(|key| self.take(key)) {
            sender.answer(Err(refused(ScheduledError::AccountGone)));
        }
    }
}

/// A sender from the moment the window asks. Forgets it if its message was not stored, also when its
/// request is dropped before that.
struct Storing {
    is_stored: bool,
    key: ScheduledKey,
    mail: Arc<ScheduledMail>,
}

impl Drop for Storing {
    fn drop(&mut self) {
        if !self.is_stored {
            self.mail.senders.take(&self.key);
        }
    }
}

impl ScheduledMail {
    /// Sends a draft once `undo` has passed, and answers when it is sent, taken back or known not to
    /// go out for now. From the moment it is stored it goes out whatever becomes of the window, or of
    /// Kisa.
    ///
    /// The sender is known when this returns, not when what it returns is first awaited. So
    /// [quitting](Self::finish_sends) waits for a message sent right before, and Undo finds it.
    ///
    /// The draft is deleted only once the server has the message. Undo or a refusal makes it a draft
    /// again, which every window is shown.
    pub fn send(
        self: &Arc<Self>,
        owner: WindowId,
        draft: DraftInput,
        undo: UndoSendSeconds,
    ) -> impl Future<Output = Reply<SendResult>> + Send + use<> {
        let asked = to_sendable(&draft).and_then(|key| {
            let answer = self.senders.add(&key, owner).ok_or(ALREADY_SENDING)?;
            let storing = Storing {
                is_stored: false,
                key,
                mail: Arc::clone(self),
            };

            Ok((storing, answer))
        });

        // The window may close before its files are copied.
        let held = self.drafts.attachments.hold(owner);

        async move {
            let (storing, answer) = asked?;
            storing
                .mail
                .clone()
                .store(storing, owner, draft, undo)
                .await?;
            drop(held);

            answer
                .await
                .unwrap_or_else(|_| Err(fallback::SEND_MESSAGE.into()))
        }
    }

    async fn store(
        &self,
        mut storing: Storing,
        owner: WindowId,
        draft: DraftInput,
        undo: UndoSendSeconds,
    ) -> Reply<()> {
        let key = storing.key.clone();
        self.recover()
            .await
            .map_err(|_| UserError::from(fallback::SEND_MESSAGE))?;
        let adoption = self
            .adopt(owner, &key, &draft, fallback::SEND_MESSAGE)
            .await?;
        let is_quitting = || self.senders.is_quitting.load(Ordering::SeqCst);
        let delay = if is_quitting() && !self.senders.unwanted().contains(&key.draft_id) {
            0
        } else {
            EpochMs::from(undo.seconds()) * 1000
        };
        let stored = begin_send(
            &self.drafts.db,
            NewSend {
                key: key.clone(),
                draft,
                attachments: adoption.attachments.clone(),
                at: (self.clock)() + delay,
                rfc_message_id: format!("<{}>", new_message_id(key.account_id.as_str())),
            },
        )
        .await;
        let previous = match stored {
            Ok(previous) => previous,
            Err(error) => {
                self.undo(adoption).await;
                return Err(refused(error));
            }
        };
        storing.is_stored = true;
        self.senders.note_stored(&key);
        self.drafts.announce_sending(owner, &key);
        self.drafts
            .delete_not_retained(previous, adoption.attachments)
            .await;

        if is_quitting() {
            self.end_undo_delays().await;
        }

        self.wake();

        Ok(())
    }

    /// Undo for a message waiting out its delay. One whose conversation has a newer reply is not
    /// taken back: it goes as it was, so nothing is lost.
    ///
    /// It counts from when this is called, so [quitting](Self::finish_sends) right after does not send
    /// the message. What it returns must still be awaited.
    pub fn cancel_send(
        self: &Arc<Self>,
        owner: WindowId,
        key: &ScheduledKey,
    ) -> impl Future<Output = Reply<CancelOutcome>> + Send + use<> {
        let window = self.senders.window_of(key);

        if window == Some(owner) {
            self.senders.set_unwanted(key, true);
        }

        let (mail, key) = (Arc::clone(self), key.clone());

        async move {
            match window {
                None => return Ok(CancelOutcome::TooLate),
                Some(window) if window != owner => return Err(NOT_THE_SENDER.into()),
                Some(_) => {}
            }

            let outcome = mail.take_back(&key).await;

            if outcome != Ok(CancelOutcome::Canceled) {
                mail.senders.set_unwanted(&key, false);

                if mail.senders.is_quitting.load(Ordering::SeqCst) {
                    mail.end_undo_delays().await;
                }
            }

            outcome
        }
    }

    async fn take_back(&self, key: &ScheduledKey) -> Reply<CancelOutcome> {
        // Its files may still be being copied.
        self.senders.stored(key).await;

        match take_back_send(&self.drafts.db, key).await {
            Ok(draft) => {
                self.drafts.announce(&draft);

                if let Some(sender) = self.senders.take(key) {
                    sender.answer(Ok(SendResult::Canceled));
                }

                Ok(CancelOutcome::Canceled)
            }
            Err(ScheduledError::Store(error)) => Err(UserError::from(error.what)),
            Err(_) => Ok(CancelOutcome::TooLate),
        }
    }

    /// Sends everything that waits for Undo, but what the user wants back, and waits until each has an
    /// answer, for quitting. What
    /// is not through when the caller stops waiting goes on at the next start.
    pub async fn finish_sends(&self) {
        self.senders.is_quitting.store(true, Ordering::SeqCst);
        self.end_undo_delays().await;
        // It cannot fail while `self` holds the other end.
        let _ = self
            .senders
            .waiting
            .subscribe()
            .wait_for(HashMap::is_empty)
            .await;
    }

    /// Waits until every message that was sent is stored, or known not to be. Quitting must wait for this.
    pub async fn sends_stored(&self) {
        // It cannot fail while `self` holds the other end.
        let _ = self
            .senders
            .waiting
            .subscribe()
            .wait_for(|waiting| waiting.values().all(|sender| sender.is_stored))
            .await;
    }

    async fn end_undo_delays(&self) {
        if send_all_now(&self.drafts.db, self.senders.unwanted())
            .await
            .is_err()
        {
            tracing::warn!("messages waiting for Undo go out at the next start");
        }

        self.wake();
    }
}
