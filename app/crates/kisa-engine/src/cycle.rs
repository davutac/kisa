//! One background cycle of an account.

use std::sync::PoisonError;
use std::time::Duration;

use kisa_contracts::EpochMs;
use kisa_db::Lane;
use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::{body_step, merge_thread_changes, relabel_step, skeleton_step, sync_account};
use kisa_store::inline_images::{
    DAY_MS, InlineImageClearing, clear_unused_inline_images, inline_image_clearing_due,
};
use tokio::time::Instant;

use crate::Engine;
use crate::account::AccountSession;
use crate::arrivals::TextSource;
use crate::error::EngineError;
use crate::sessions::SessionLane;
use crate::worker::{CycleOutcome, PassEnded};

/// How long one cycle works before syncing new mail again.
const CYCLE_BUDGET: Duration = Duration::from_secs(20);
/// Bodies of mail this recent are downloaded before older ones.
const RECENT_BODY_WINDOW_MS: EpochMs = 365 * DAY_MS;

impl Engine {
    /// Catches up with the server, then spends the budget on what is not cached yet, newest first.
    /// Answers whether any of that is left, so the loop knows whether to go on at once or wait.
    pub(crate) async fn background_cycle(
        &self,
        account_id: &AccountId,
        pass_ended: PassEnded<'_>,
    ) -> Result<CycleOutcome, EngineError> {
        let account = self.require_account(account_id).await?;
        let mut session = self.session(&account, SessionLane::Background).await?;
        let worked = self
            .work_through(account_id, &mut session, pass_ended)
            .await;

        Ok(session.finish(worked).await?)
    }

    async fn work_through(
        &self,
        account_id: &AccountId,
        session: &mut AccountSession,
        pass_ended: PassEnded<'_>,
    ) -> Result<CycleOutcome, MailError> {
        let synced = {
            let state = self.account_state(account_id);
            let mut drift = state.drift.lock().await;
            // Takes a cache turn for each mailbox, so a change the user makes waits for one
            // mailbox at most rather than for the whole pass.
            let mut scope = session.scope_taking_turns();
            scope.drift = Some(&mut drift);

            sync_account(&mut scope).await
        };
        pass_ended.report(synced.is_ok());
        let synced = synced?;

        self.publish_changes(account_id, &synced, &[]).await?;
        self.announce_arrivals(
            account_id,
            &synced.arrived,
            TextSource::Session(&mut session.scope()),
        )
        .await?;
        self.publish_progress(account_id, true).await?;
        self.clear_unused_inline_images(account_id).await;

        let deadline = Instant::now() + CYCLE_BUDGET;

        while Instant::now() < deadline {
            let mut saved = Vec::new();
            let stepped = self.step(account_id, session, &mut saved).await;

            if stepped.is_ok() && saved.is_empty() {
                self.publish_progress(account_id, true).await?;

                return Ok(CycleOutcome::Done { more_work: false });
            }

            // Also what the steps before a failed one saved: the next pass finds it cached, and
            // reports nothing of it.
            self.publish_changes(account_id, &merge_thread_changes(saved), &[])
                .await?;
            stepped?;
            self.publish_progress(account_id, false).await?;
        }

        Ok(CycleOutcome::Done { more_work: true })
    }

    /// One step of each kind of work left, the most wanted first. What each saved is added to
    /// `saved`; nothing is when none is left.
    async fn step(
        &self,
        account_id: &AccountId,
        session: &mut AccountSession,
        saved: &mut Vec<ThreadChanges>,
    ) -> Result<(), MailError> {
        {
            // Labels of mail that is already shown come before older mail.
            let _turn = self.cache_turn(account_id).await;
            saved.extend(relabel_step(&mut session.scope()).await?);
        }
        let skeleton = {
            let _turn = self.cache_turn(account_id).await;

            skeleton_step(&mut session.scope()).await?
        };
        let is_walked = skeleton.is_none();
        saved.extend(skeleton);

        let since = self.now() - RECENT_BODY_WINDOW_MS;
        let recent = body_step(&mut session.scope(), Some(since)).await?;
        let has_recent = recent.is_some();
        saved.extend(recent);

        if is_walked && !has_recent {
            saved.extend(body_step(&mut session.scope(), None).await?);
        }

        Ok(())
    }

    /// Clears the inline images not shown for as long as the user keeps them, at most once a day.
    /// Failing only leaves them for the next cycle.
    async fn clear_unused_inline_images(&self, account_id: &AccountId) {
        let state = self.account_state(account_id);
        let now = self.now();
        let last = *state
            .inline_image_clearing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let retention = (self.0.options.inline_image_retention)();

        let Some(retention_days) = inline_image_clearing_due(last, retention.days(), now) else {
            return;
        };
        let used_before = now - EpochMs::from(retention_days) * DAY_MS;

        match clear_unused_inline_images(self.db(), Lane::Background, account_id, used_before).await
        {
            Ok(()) => {
                *state
                    .inline_image_clearing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(InlineImageClearing {
                    at: now,
                    retention_days,
                });
            }
            Err(error) => tracing::warn!(%error, "unused inline images are kept"),
        }
    }
}
