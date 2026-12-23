//! Sends scheduled mail when it is due. One task does all of it, one message at a time.
//!
//! What must hold: a message is handed to a server only after it is stored as `sending`, and one
//! whose outcome is not known is looked for in sent mail, never sent again unasked.

use std::collections::HashMap;
use std::time::Duration;

use kisa_contracts::{
    AccountId, AttentionReason, EpochMs, OutcomeKind, ScheduledChangeKind, ScheduledKey,
};
use kisa_db::StoreError;
use kisa_mail::Fut;
use kisa_store::scheduled::delivery::{self, Claimed};
use kisa_store::scheduled::outcomes;
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

use super::ScheduledMail;
use super::validation::deliverable_recipients;
use crate::attachments::{AttachmentError, exceeds_limit, load_all, recover_inline_content_ids};
use crate::mail_send::NewMail;
use crate::off_thread;
use crate::signature::{SignatureError, sign};

/// The longest the worker waits while there is anything to do, since its clock stands still while
/// the computer sleeps; and how long it leaves what it could not do before it tries again.
const POLL: Duration = Duration::from_secs(30);
const POLL_MS: EpochMs = 30_000;
/// How long a message that servers keep putting off is tried.
const RETRY_WINDOW_MS: EpochMs = 24 * 60 * 60 * 1000;
const FIRST_RETRY_MS: EpochMs = 60_000;
const LONGEST_RETRY_MS: EpochMs = 60 * 60 * 1000;

/// How the worker reaches mail servers.
pub trait ScheduledDelivery: Send + Sync {
    /// Whether it makes sense to try at all.
    fn is_online(&self) -> bool;
    /// Hands a message to its account's server. The worker waits for the answer even when it is
    /// told to stop.
    fn send(&self, mail: NewMail) -> Fut<'_, Result<(), DeliveryFailure>>;
    /// Looks for a message in the account's sent mail.
    fn find_sent<'a>(
        &'a self,
        account_id: &'a AccountId,
        rfc_message_id: &'a str,
    ) -> Fut<'a, SentLookup>;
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
}

struct Worker<'a> {
    delivery: &'a dyn ScheduledDelivery,
    /// Unanswered messages not to be looked for before then. A server needs time to file one.
    look_after: HashMap<ScheduledKey, Instant>,
    mail: &'a ScheduledMail,
    presenter: &'a dyn OutcomePresenter,
    stop: &'a CancellationToken,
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
        let mut worker = Worker {
            delivery,
            look_after: HashMap::new(),
            mail: self,
            presenter,
            stop,
        };

        if !worker.release_earlier_claims().await {
            return;
        }

        while !stop.is_cancelled() {
            if let Err(error) = worker.work().await {
                tracing::warn!(%error, "scheduled mail could not be worked on");
            }

            let wait = worker.until_next().await;
            tokio::select! {
                () = stop.cancelled() => return,
                () = self.wake.notified() => {}
                () = sleep(wait.unwrap_or_default()), if wait.is_some() => {}
            }
        }
    }
}

impl Worker<'_> {
    /// Nothing may be claimed until this is done. Answers whether it was, before the stop.
    async fn release_earlier_claims(&self) -> bool {
        let mut pause = Duration::from_secs(1);

        while delivery::release_all(self.db()).await.is_err() {
            tokio::select! {
                () = self.stop.cancelled() => return false,
                () = sleep(pause) => pause = POLL.min(pause * 2),
            }
        }

        true
    }

    async fn work(&mut self) -> Result<(), StoreError> {
        // First, so that a failure further down does not keep them back.
        self.tell_outcomes().await?;
        self.look_for_unanswered().await?;

        while !self.stop.is_cancelled() && self.delivery.is_online() {
            let Some(claimed) = delivery::claim_due(self.db()).await? else {
                break;
            };
            self.attempt(claimed).await?;
        }

        Ok(())
    }

    /// How long to wait for the next thing to do; `None` until something is scheduled.
    async fn until_next(&self) -> Option<Duration> {
        let next_look = self
            .look_after
            .values()
            .min()
            .map(|at| at.saturating_duration_since(Instant::now()));
        let next_attempt = match delivery::next_attempt_at(self.db()).await {
            // Overdue, and yet not sent: as when offline.
            Ok(at) => at.map(|at| match at - (self.mail.clock)() {
                left if left > 0 => Duration::from_millis(left.unsigned_abs()),
                _ => POLL,
            }),
            Err(_) => Some(POLL),
        };

        [next_look, next_attempt]
            .into_iter()
            .flatten()
            .min()
            .map(|wait| wait.min(POLL))
    }

    async fn attempt(&mut self, claimed: Claimed) -> Result<(), StoreError> {
        let (key, attempt_id) = (claimed.key.clone(), claimed.attempt_id.clone());
        let history = (claimed.attempt_count, claimed.rate_limit_started_at);
        let ready = tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(Unready::Later),
            ready = self.prepare(claimed) => ready,
        };

        let mail = match ready {
            Ok(mail) => mail,
            Err(Unready::Later) => {
                delivery::release(self.db(), &key, &attempt_id, POLL_MS).await?;

                return Ok(());
            }
            Err(Unready::Attention(reason)) => {
                return self.need_attention(&key, &attempt_id, reason).await;
            }
        };

        // Not sent unless this is stored: the account can have been disconnected meanwhile.
        if !delivery::mark_sending(self.db(), &key, &attempt_id).await? {
            return Ok(());
        }

        // Kept until the outcome is stored, whatever goes wrong before that.
        self.look_later(&key, None);
        self.mail.announce(&key, ScheduledChangeKind::Upsert);

        match self.delivery.send(mail).await {
            Ok(()) => {
                let was_marked = delivery::mark_sent(self.db(), &key, &attempt_id).await?;
                self.look_after.remove(&key);

                if was_marked {
                    self.mail.announce(&key, ScheduledChangeKind::Remove);
                    self.tell_outcomes().await?;
                }
            }
            Err(DeliveryFailure::Unknown) => self.look_later(&key, None),
            Err(DeliveryFailure::Refused(reason)) => {
                self.need_attention(&key, &attempt_id, reason).await?;
                self.look_after.remove(&key);
            }
            Err(DeliveryFailure::Deferred { retry_after }) => {
                self.put_off(&key, &attempt_id, history, retry_after)
                    .await?;
                self.look_after.remove(&key);
            }
        }

        Ok(())
    }

    async fn prepare(&self, claimed: Claimed) -> Result<NewMail, Unready> {
        let Claimed {
            draft,
            key,
            rfc_message_id,
            ..
        } = claimed;
        let recipients = deliverable_recipients(&draft, &key.account_id)
            .ok_or(Unready::Attention(AttentionReason::MessageInvalid))?;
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
            SignatureError::AnotherAccount => Unready::Attention(AttentionReason::MessageInvalid),
            SignatureError::Store(_) => Unready::Later,
        })?;

        Ok(NewMail {
            account_id: key.account_id,
            attachments,
            body,
            message_id: Some(rfc_message_id),
            recipients,
            subject: draft.subject,
        })
    }

    /// Waits longer after each attempt, for a day at most. The day is judged after an attempt that
    /// failed and never before one: a message is still tried once if the day ran out while the app
    /// was closed or offline.
    async fn put_off(
        &mut self,
        key: &ScheduledKey,
        attempt_id: &str,
        (earlier_attempts, started_at): (u32, Option<EpochMs>),
        retry_after: Option<Duration>,
    ) -> Result<(), StoreError> {
        let now = (self.mail.clock)();
        let since = started_at.unwrap_or(now);

        if now - since >= RETRY_WINDOW_MS {
            return self
                .need_attention(key, attempt_id, AttentionReason::RateLimitExhausted)
                .await;
        }

        let next =
            (now + retry_delay_ms(earlier_attempts, retry_after)).min(since + RETRY_WINDOW_MS);

        if delivery::retry_later(self.db(), key, attempt_id, next, since).await? {
            self.mail.announce(key, ScheduledChangeKind::Upsert);
        }

        Ok(())
    }

    async fn need_attention(
        &self,
        key: &ScheduledKey,
        attempt_id: &str,
        reason: AttentionReason,
    ) -> Result<(), StoreError> {
        if delivery::mark_attention(self.db(), key, attempt_id, reason).await? {
            self.mail.announce(key, ScheduledChangeKind::Upsert);
            self.tell_outcomes().await?;
        }

        Ok(())
    }

    /// Settles messages an earlier run or attempt left without an answer.
    async fn look_for_unanswered(&mut self) -> Result<(), StoreError> {
        let unanswered = delivery::list_unanswered(self.db()).await?;
        self.look_after
            .retain(|key, _| unanswered.iter().any(|item| item.key == *key));

        for item in unanswered {
            let is_early = self
                .look_after
                .get(&item.key)
                .is_some_and(|at| *at > Instant::now());

            if is_early {
                continue;
            }

            if !self.delivery.is_online() {
                self.look_later(&item.key, None);
                continue;
            }

            let lookup = tokio::select! {
                biased;
                () = self.stop.cancelled() => return Ok(()),
                lookup = self.delivery.find_sent(&item.key.account_id, &item.rfc_message_id) => lookup,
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
                self.tell_outcomes().await?;
            }

            self.look_after.remove(&item.key);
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

    fn look_later(&mut self, key: &ScheduledKey, retry_after: Option<Duration>) {
        let pause = retry_after.map_or(POLL, |retry_after| retry_after.max(POLL));
        self.look_after.insert(key.clone(), Instant::now() + pause);
    }

    fn db(&self) -> &kisa_db::Db {
        &self.mail.drafts.db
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
