//! Sends mail when it is due. One task does all of it, a few messages at a time, so that a server that
//! does not answer holds up no other account.
//!
//! What must hold: a message is handed to a server only after it is stored as `sending`, and one
//! whose outcome is not known is looked for in sent mail, never sent again unasked.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt};
use kisa_contracts::{
    AccountId, AttentionReason, DraftKind, EpochMs, OutcomeKind, ReplyAction, ScheduledChangeKind,
    ScheduledKey, SendResult, ThreadKey, UserError, fallback,
};
use kisa_db::StoreError;
use kisa_mail::Fut;
use kisa_mail::smtp::HandOverPermit;
use kisa_store::scheduled::delivery::{self, Claim, Claimed, Unanswered};
use kisa_store::scheduled::{cancel_to_stash, outcomes, sends};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

use super::ScheduledMail;
use super::validation::deliverable_recipients;
use crate::attachments::{AttachmentError, exceeds_limit, load_all, recover_inline_content_ids};
use crate::mail_send::{NewMail, OutgoingMail, ReplyMail};
use crate::off_thread;
use crate::signature::{SignatureError, sign};

/// The longest the worker waits while there is anything to do, since its clock stands still while
/// the computer sleeps; and how long it leaves what it could not do before it tries again.
const POLL: Duration = Duration::from_secs(30);
const POLL_MS: EpochMs = 30_000;
/// How many messages are sent at once.
const AT_ONCE: usize = 4;
/// How long a message that servers keep putting off is tried.
const RETRY_WINDOW_MS: EpochMs = 24 * 60 * 60 * 1000;
const FIRST_RETRY_MS: EpochMs = 60_000;
const LONGEST_RETRY_MS: EpochMs = 60 * 60 * 1000;

/// Hands a message that is written out to its account's server, and answers the recipients it refused
/// while it took the message for others. It asks for the permit right before the server gets the message,
/// so that a start after a crash knows of any earlier moment that nothing was sent. The worker waits for
/// the answer even when it is told to stop.
pub type HandOver<'a> =
    Box<dyn FnOnce(HandOverPermit) -> Fut<'a, Result<Vec<String>, NotSent>> + Send + 'a>;

/// How the worker reaches mail servers.
pub trait ScheduledDelivery: Send + Sync {
    /// Whether it makes sense to try at all.
    fn is_online(&self) -> bool;
    /// Does all that sending needs beforehand, as fetching what a forward carries. Nothing is sent
    /// until what this answers is called, so the worker can stop it halfway.
    fn write(&self, mail: OutgoingMail) -> Fut<'_, Result<HandOver<'_>, NotSent>>;
    /// Looks for a message in the account's sent mail.
    fn find_sent<'a>(
        &'a self,
        account_id: &'a AccountId,
        rfc_message_id: &'a str,
    ) -> Fut<'a, SentLookup>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotSent {
    pub failure: DeliveryFailure,
    /// Why, for the window that sent the message.
    pub message: UserError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryFailure {
    /// Nothing was sent, and it can work later.
    Deferred { retry_after: Option<Duration> },
    /// Nothing was sent, and only the user can change that.
    Refused(AttentionReason),
    /// It may have been sent.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SentLookup {
    Found,
    /// It is not there, or cannot be looked for until the user does something.
    Missing,
    /// It could not be looked for now.
    Later {
        retry_after: Option<Duration>,
    },
}

/// Tells the user what became of a message.
pub trait OutcomePresenter: Send + Sync {
    /// In the main window if it is showing and ready, and otherwise as a notification. `false`
    /// when neither can be done, and then the user is told later.
    fn present(&self, key: &ScheduledKey, kind: OutcomeKind) -> bool;
}

/// Why a claimed message was not handed to the server.
enum Unready {
    Attention(AttentionReason),
    Later,
    NotWritten(NotSent),
}

/// How an attempt left a message.
enum Ended {
    /// It is gone, and whoever sent it was told if they still listen.
    Settled,
    /// It is still to go out, or its outcome to be found or told of. This is for the window that sent
    /// it.
    Open(SendResult),
}

/// A message whose attempt ended without its state being stored, as when the disk was full.
struct Stranded {
    attempt_id: String,
    is_on_its_way: bool,
    key: ScheduledKey,
}

type Work<'a> = Fut<'a, Result<(), StoreError>>;

struct Worker<'a> {
    delivery: &'a dyn ScheduledDelivery,
    /// Messages that an attempt has.
    in_flight: Mutex<HashSet<ScheduledKey>>,
    is_looking: AtomicBool,
    /// Unanswered messages not to be looked for before then. A server needs time to file one.
    look_after: Mutex<HashMap<ScheduledKey, Instant>>,
    mail: &'a ScheduledMail,
    presenter: &'a dyn OutcomePresenter,
    stop: &'a CancellationToken,
    stranded: Mutex<Vec<Stranded>>,
}

impl ScheduledMail {
    /// Sends what is due until told to stop. A message on its way to a server then is still waited
    /// for, so that its outcome is not lost.
    pub async fn run(
        &self,
        delivery: &dyn ScheduledDelivery,
        presenter: &dyn OutcomePresenter,
        stop: &CancellationToken,
    ) {
        let worker = Worker {
            delivery,
            in_flight: Mutex::default(),
            is_looking: AtomicBool::new(false),
            look_after: Mutex::default(),
            mail: self,
            presenter,
            stop,
            stranded: Mutex::default(),
        };

        if !worker.recover().await {
            return;
        }

        let mut under_way = FuturesUnordered::new();

        while !stop.is_cancelled() {
            log_failure(worker.begin_work(&mut under_way).await);

            let wait = worker.until_next().await;
            tokio::select! {
                () = stop.cancelled() => break,
                () = self.wake.notified() => {}
                Some(ended) = under_way.next() => log_failure(ended),
                () = sleep(wait.unwrap_or_default()), if wait.is_some() => {}
            }
        }

        while let Some(ended) = under_way.next().await {
            log_failure(ended);
            log_failure(worker.tell_outcomes().await);
        }
    }
}

/// A permit that is given or refused by whoever has the other end, and refused once that is gone.
fn hand_over_permit() -> (
    HandOverPermit,
    mpsc::UnboundedReceiver<oneshot::Sender<bool>>,
) {
    let (asks, asked) = mpsc::unbounded_channel();
    let permit = move || -> Fut<'static, bool> {
        let (reply, replied) = oneshot::channel();
        let is_asked = asks.send(reply).is_ok();

        Box::pin(async move { is_asked && replied.await.unwrap_or(false) })
    };

    (Arc::new(permit), asked)
}

fn log_failure(ended: Result<(), StoreError>) {
    if let Err(error) = ended {
        tracing::warn!(%error, "mail to send could not be worked on");
    }
}

impl<'a> Worker<'a> {
    /// Nothing may be claimed until this is done. Answers whether it was, before the stop.
    async fn recover(&self) -> bool {
        let mut pause = Duration::from_secs(1);

        while self.mail.recover().await.is_err() {
            tokio::select! {
                () = self.stop.cancelled() => return false,
                () = sleep(pause) => pause = POLL.min(pause * 2),
            }
        }

        true
    }

    async fn begin_work<'w>(
        &'w self,
        under_way: &mut FuturesUnordered<Work<'w>>,
    ) -> Result<(), StoreError> {
        // First, so that a failure further down does not keep them back.
        self.tell_outcomes().await?;
        self.free_stranded().await?;

        let unanswered = self.to_look_for().await?;

        if !unanswered.is_empty() {
            self.is_looking.store(true, Ordering::Relaxed);
            under_way.push(Box::pin(async move {
                let ended = self.look_for(unanswered).await;
                self.is_looking.store(false, Ordering::Relaxed);

                ended
            }));
        }

        if !self.delivery.is_online() {
            return self.reveal_due().await;
        }

        while !self.stop.is_cancelled() && lock(&self.in_flight).len() < AT_ONCE {
            let claimed = match delivery::claim_due(self.db(), self.mail.senders.unwanted()).await?
            {
                Some(Claim::Message(claimed)) => claimed,
                Some(Claim::Unreadable(key)) => {
                    tracing::warn!("a message to send cannot be read");
                    self.reveal(&key, SendResult::NeedsAttention).await?;
                    // So that the user is told of it.
                    self.mail.wake();
                    continue;
                }
                None => break,
            };
            lock(&self.in_flight).insert(claimed.key.clone());
            under_way.push(Box::pin(self.attempt(claimed)));
        }

        Ok(())
    }

    /// How long to wait for the next thing to do; `None` until something is scheduled.
    async fn until_next(&self) -> Option<Duration> {
        let next_look = if self.is_looking.load(Ordering::Relaxed) {
            None
        } else {
            lock(&self.look_after)
                .values()
                .min()
                .map(|at| at.saturating_duration_since(Instant::now()))
        };
        let next_attempt = match delivery::next_attempt_at(self.db()).await {
            // Overdue, and yet not sent: as when offline.
            Ok(at) => at.map(|at| match at - (self.mail.clock)() {
                left if left > 0 => Duration::from_millis(left.unsigned_abs()),
                _ => POLL,
            }),
            Err(_) => Some(POLL),
        };

        let next_rescue = (!lock(&self.stranded).is_empty()).then_some(POLL);

        [next_look, next_attempt, next_rescue]
            .into_iter()
            .flatten()
            .min()
            .map(|wait| wait.min(POLL))
    }

    /// The windows that sent these hear that they go out later.
    async fn reveal_due(&self) -> Result<(), StoreError> {
        let unwanted = self.mail.senders.unwanted();

        for key in sends::list_due_sends(self.db(), (self.mail.clock)()).await? {
            if unwanted.contains(&key.draft_id) {
                continue;
            }

            self.reveal(&key, SendResult::Waiting).await?;
        }

        Ok(())
    }

    /// Has messages tried again whose attempt could not store how it ended. What was handed to a server
    /// is not touched: it is looked for in sent mail.
    async fn free_stranded(&self) -> Result<(), StoreError> {
        loop {
            let Some(Stranded {
                attempt_id,
                is_on_its_way,
                key,
            }) = lock(&self.stranded).pop()
            else {
                return Ok(());
            };
            let freed = async {
                if is_on_its_way {
                    sends::reveal_send(self.db(), &key).await?;
                }

                delivery::release(self.db(), &key, &attempt_id, POLL_MS).await
            };

            if let Err(error) = freed.await {
                lock(&self.stranded).push(Stranded {
                    attempt_id,
                    is_on_its_way,
                    key,
                });

                return Err(error);
            }

            self.mail.announce(&key, ScheduledChangeKind::Upsert);
        }
    }

    /// Goes on with a message as scheduled mail, and tells the window that sent it.
    async fn reveal(&self, key: &ScheduledKey, result: SendResult) -> Result<(), StoreError> {
        let revealed = sends::reveal_send(self.db(), key).await;
        let drafts = &self.mail.drafts;
        drafts.announce_removal(Some(&key.account_id), &key.draft_id, None);
        self.mail.announce(key, ScheduledChangeKind::Upsert);

        // Also if that failed: it is listed after the next start, and goes out all the same.
        if let Some(sender) = self.mail.senders.take(key) {
            sender.answer(Ok(result));
        }

        revealed
    }

    /// Tries to send a message, and sees that it is found again however that ends.
    async fn attempt(&self, claimed: Claimed) -> Result<(), StoreError> {
        let (key, attempt_id) = (claimed.key.clone(), claimed.attempt_id.clone());
        let is_on_its_way = claimed.is_on_its_way;
        let is_handed_over = AtomicBool::new(false);
        let ended = self.deliver(claimed, &is_handed_over).await;
        let (left, mut stored) = match ended {
            Ok(Ended::Settled) => (None, Ok(())),
            Ok(Ended::Open(result)) => (Some(result), Ok(())),
            // It may have been sent all the same.
            Err(error) if is_handed_over.load(Ordering::Relaxed) => {
                self.look_later(&key, None);

                (Some(SendResult::Unconfirmed), Err(error))
            }
            Err(error) => (Some(SendResult::Waiting), Err(error)),
        };

        if let Some(result) = left
            && is_on_its_way
        {
            stored = stored.and(self.reveal(&key, result).await);
        }

        if stored.is_err() {
            lock(&self.stranded).push(Stranded {
                attempt_id,
                is_on_its_way,
                key: key.clone(),
            });
        }

        // Last, so that it is not looked for while this is still at it.
        lock(&self.in_flight).remove(&key);

        stored
    }

    async fn deliver(
        &self,
        claimed: Claimed,
        is_handed_over: &AtomicBool,
    ) -> Result<Ended, StoreError> {
        let (key, attempt_id) = (claimed.key.clone(), claimed.attempt_id.clone());
        let is_on_its_way = claimed.is_on_its_way;
        let history = (claimed.attempt_count, claimed.rate_limit_started_at);
        let writing = async {
            let mail = self.prepare(claimed).await?;

            self.delivery.write(mail).await.map_err(Unready::NotWritten)
        };
        let ready = tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(Unready::Later),
            ready = writing => ready,
        };

        let hand_over = match ready {
            Ok(hand_over) => hand_over,
            Err(Unready::Later) => {
                delivery::release(self.db(), &key, &attempt_id, POLL_MS).await?;

                return Ok(Ended::Open(SendResult::Waiting));
            }
            Err(Unready::Attention(reason)) => {
                return self
                    .need_attention(&key, &attempt_id, reason, explain(reason).into())
                    .await;
            }
            Err(Unready::NotWritten(not_sent)) => {
                return self
                    .was_not_sent(&key, &attempt_id, history, not_sent)
                    .await;
            }
        };

        let (permit, mut asked) = hand_over_permit();
        let mut handing_over = hand_over(permit);
        let answer = loop {
            tokio::select! {
                biased;
                answer = &mut handing_over => break answer,
                Some(reply) = asked.recv() => {
                    // Not sent unless this is stored: the account can have been disconnected
                    // meanwhile.
                    let stored = delivery::mark_sending(self.db(), &key, &attempt_id).await;
                    let is_stored = matches!(stored, Ok(true));

                    if is_stored {
                        is_handed_over.store(true, Ordering::Relaxed);

                        if !is_on_its_way {
                            self.mail.announce(&key, ScheduledChangeKind::Upsert);
                        }
                    }

                    log_failure(stored.map(drop));
                    let _ = reply.send(is_stored);
                }
            }
        };

        match answer {
            Ok(refused_recipients) => self.was_sent(&key, &attempt_id, refused_recipients).await,
            Err(not_sent) => {
                self.was_not_sent(&key, &attempt_id, history, not_sent)
                    .await
            }
        }
    }

    async fn was_not_sent(
        &self,
        key: &ScheduledKey,
        attempt_id: &str,
        history: (u32, Option<EpochMs>),
        NotSent { failure, message }: NotSent,
    ) -> Result<Ended, StoreError> {
        match failure {
            DeliveryFailure::Unknown => {
                self.look_later(key, None);

                Ok(Ended::Open(SendResult::Unconfirmed))
            }
            DeliveryFailure::Refused(reason) => {
                self.need_attention(key, attempt_id, reason, message).await
            }
            DeliveryFailure::Deferred { retry_after } => {
                self.put_off(key, attempt_id, history, retry_after, message)
                    .await
            }
        }
    }

    async fn prepare(&self, claimed: Claimed) -> Result<OutgoingMail, Unready> {
        let Claimed {
            draft,
            key,
            rfc_message_id,
            ..
        } = claimed;
        let invalid = || Unready::Attention(AttentionReason::MessageInvalid);
        let recipients = deliverable_recipients(&draft, &key.account_id).ok_or_else(invalid)?;
        let records = draft
            .attachments
            .into_iter()
            .collect::<Option<Vec<_>>>()
            // The user's own file could have become anything since. Only a copy is sent unasked.
            .filter(|records| records.iter().all(|record| record.is_app_owned))
            .ok_or(Unready::Attention(AttentionReason::AttachmentInvalid))?;

        // Before any file is opened.
        if exceeds_limit(&records) {
            return Err(Unready::Attention(AttentionReason::AttachmentTooLarge));
        }

        let records = recover_inline_content_ids(&draft.body.html, records);
        let mut attachments = off_thread(move || load_all(records))
            .await
            .map_err(|error| Unready::Attention(attention_for(&error)))?;
        let body = sign(
            self.db(),
            &key.account_id,
            draft.body,
            draft.signature.as_ref(),
            &mut attachments,
        )
        .await
        .map_err(|error| match error {
            SignatureError::AnotherAccount => invalid(),
            SignatureError::Store(_) => Unready::Later,
        })?;
        let action = match draft.kind {
            DraftKind::New => {
                return Ok(OutgoingMail::New(NewMail {
                    account_id: key.account_id,
                    attachments,
                    body,
                    message_id: Some(rfc_message_id),
                    recipients,
                    subject: draft.subject,
                }));
            }
            DraftKind::Forward => ReplyAction::Forward,
            DraftKind::Reply => ReplyAction::Reply,
            DraftKind::ReplyAll => ReplyAction::ReplyAll,
        };

        Ok(OutgoingMail::Reply(ReplyMail {
            action,
            attachments,
            body,
            message_id: draft.message_id.ok_or_else(invalid)?,
            recipients,
            rfc_message_id: Some(rfc_message_id),
            thread: ThreadKey {
                account_id: key.account_id,
                thread_id: draft.thread_id.ok_or_else(invalid)?,
            },
        }))
    }

    async fn was_sent(
        &self,
        key: &ScheduledKey,
        attempt_id: &str,
        refused_recipients: Vec<String>,
    ) -> Result<Ended, StoreError> {
        if !delivery::mark_sent(self.db(), key, attempt_id).await? {
            return Ok(Ended::Open(SendResult::Unconfirmed));
        }

        self.mail.announce(key, ScheduledChangeKind::Remove);

        // Then the user is told of it as of scheduled mail.
        if !self.mail.senders.is_waiting(key) {
            return Ok(Ended::Open(SendResult::Sent { refused_recipients }));
        }

        let drafts = &self.mail.drafts;

        // A draft left behind invites sending it twice, but the message is out: this cannot make the
        // send fail. The next start deletes it.
        match sends::finish_send(self.db(), key).await {
            Ok(Some(removed)) => {
                drafts
                    .delete_files_of(key.draft_id.clone(), removed.attachments)
                    .await;
            }
            Ok(None) => {}
            Err(_) => tracing::warn!("message sent, but its draft was not removed"),
        }

        drafts.announce_removal(Some(&key.account_id), &key.draft_id, None);

        if let Some(sender) = self.mail.senders.take(key) {
            sender.answer(Ok(SendResult::Sent { refused_recipients }));
        }

        Ok(Ended::Settled)
    }

    /// Waits longer after each attempt, for a day at most. The day is judged after an attempt that
    /// failed and never before one: a message is still tried once if the day ran out while the app
    /// was closed or offline.
    async fn put_off(
        &self,
        key: &ScheduledKey,
        attempt_id: &str,
        (earlier_attempts, started_at): (u32, Option<EpochMs>),
        retry_after: Option<Duration>,
        message: UserError,
    ) -> Result<Ended, StoreError> {
        let now = (self.mail.clock)();
        let since = started_at.unwrap_or(now);

        if now - since >= RETRY_WINDOW_MS {
            return self
                .need_attention(
                    key,
                    attempt_id,
                    AttentionReason::RateLimitExhausted,
                    message,
                )
                .await;
        }

        let next =
            (now + retry_delay_ms(earlier_attempts, retry_after)).min(since + RETRY_WINDOW_MS);

        let attempts = earlier_attempts.saturating_add(1);

        if delivery::retry_later(self.db(), key, attempt_id, attempts, next, since).await? {
            self.mail.announce(key, ScheduledChangeKind::Upsert);
        }

        Ok(Ended::Open(SendResult::Waiting))
    }

    /// Only the user can go on with it. The window that sent it gets the draft back, if it still
    /// listens and the conversation has no newer reply.
    async fn need_attention(
        &self,
        key: &ScheduledKey,
        attempt_id: &str,
        reason: AttentionReason,
        message: UserError,
    ) -> Result<Ended, StoreError> {
        if !delivery::mark_attention(self.db(), key, attempt_id, reason).await? {
            return Ok(Ended::Open(SendResult::NeedsAttention));
        }

        self.mail.announce(key, ScheduledChangeKind::Upsert);

        if !self.mail.senders.is_waiting(key) {
            return Ok(Ended::Open(SendResult::NeedsAttention));
        }

        let Ok(draft) = cancel_to_stash(self.db(), key).await else {
            return Ok(Ended::Open(SendResult::NeedsAttention));
        };
        self.mail.drafts.announce(&draft);
        self.mail.announce(key, ScheduledChangeKind::Remove);

        if let Some(sender) = self.mail.senders.take(key) {
            sender.answer(Err(message));
        }

        Ok(Ended::Settled)
    }

    /// The unanswered messages that it is time to look for.
    async fn to_look_for(&self) -> Result<Vec<Unanswered>, StoreError> {
        if self.is_looking.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }

        let mut unanswered = delivery::list_unanswered(self.db()).await?;
        let mut look_after = lock(&self.look_after);
        look_after.retain(|key, _| unanswered.iter().any(|item| item.key == *key));
        let in_flight = lock(&self.in_flight);
        let now = Instant::now();
        unanswered.retain(|item| {
            !in_flight.contains(&item.key) && look_after.get(&item.key).is_none_or(|at| *at <= now)
        });
        // Again in a while, unless that finds them.
        look_after.extend(unanswered.iter().map(|item| (item.key.clone(), now + POLL)));

        Ok(unanswered)
    }

    /// Settles messages an earlier run or attempt left without an answer.
    async fn look_for(&self, unanswered: Vec<Unanswered>) -> Result<(), StoreError> {
        for item in unanswered {
            if !self.delivery.is_online() {
                return Ok(());
            }

            let lookup = match &item.rfc_message_id {
                None => SentLookup::Missing,
                Some(rfc_message_id) => tokio::select! {
                    biased;
                    () = self.stop.cancelled() => return Ok(()),
                    lookup = self.delivery.find_sent(&item.key.account_id, rfc_message_id) => lookup,
                },
            };
            let was_sent = match lookup {
                SentLookup::Found => true,
                SentLookup::Missing => false,
                SentLookup::Later { retry_after } => {
                    self.look_later(&item.key, retry_after);
                    continue;
                }
            };

            if delivery::settle_unanswered(self.db(), &item.key, was_sent).await? {
                self.mail.announce(
                    &item.key,
                    if was_sent {
                        ScheduledChangeKind::Remove
                    } else {
                        ScheduledChangeKind::Upsert
                    },
                );
                // Only the worker's own loop tells of it, so that nothing is told twice.
                self.mail.wake();
            }

            lock(&self.look_after).remove(&item.key);
        }

        Ok(())
    }

    /// Tells the user of every outcome not told yet, and deletes what was sent.
    async fn tell_outcomes(&self) -> Result<(), StoreError> {
        for outcome in outcomes::list_untold(self.db()).await? {
            if !self.presenter.present(&outcome.key, outcome.kind) {
                continue;
            }

            if let Some(removed) = outcomes::mark_told(self.db(), &outcome).await? {
                self.mail
                    .drafts
                    .delete_files_of(outcome.key.draft_id, removed.attachments)
                    .await;
            }
        }

        Ok(())
    }

    fn look_later(&self, key: &ScheduledKey, retry_after: Option<Duration>) {
        let pause = retry_after.map_or(POLL, |retry_after| retry_after.max(POLL));
        lock(&self.look_after).insert(key.clone(), Instant::now() + pause);
    }

    fn db(&self) -> &'a kisa_db::Db {
        &self.mail.drafts.db
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a message could not even be handed over, for the window that sent it.
fn explain(reason: AttentionReason) -> &'static str {
    match reason {
        AttentionReason::AttachmentChanged => "An attachment changed after it was attached",
        AttentionReason::AttachmentInvalid => "An attachment is no longer available",
        AttentionReason::AttachmentMissing => "An attachment is missing",
        AttentionReason::AttachmentTooLarge => "The attachments are too large to send",
        _ => fallback::SEND_MESSAGE,
    }
}

fn attention_for(error: &AttachmentError) -> AttentionReason {
    match error {
        AttachmentError::Refused(_) => AttentionReason::AttachmentChanged,
        AttachmentError::Missing => AttentionReason::AttachmentMissing,
        AttachmentError::Unavailable => AttentionReason::AttachmentInvalid,
    }
}

/// A minute, doubled with every earlier attempt up to an hour, or longer if the server says so.
fn retry_delay_ms(earlier_attempts: u32, retry_after: Option<Duration>) -> EpochMs {
    let doubled = FIRST_RETRY_MS << earlier_attempts.min(6);
    let asked = retry_after.map_or(0, |asked| {
        EpochMs::try_from(asked.as_millis()).unwrap_or(EpochMs::MAX / 2)
    });

    doubled.min(LONGEST_RETRY_MS).max(asked)
}
