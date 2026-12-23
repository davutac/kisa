//! Waiting for an account's server to have news.

use std::time::Duration;

use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::store::{MailAccount, MailStore};
use kisa_mail::watch::{
    MailboxWatchOptions, MailboxWatchOutcome, WatchTarget, watch_for_news, watch_targets,
    watch_together,
};
use tokio_util::sync::CancellationToken;

use crate::Engine;
use crate::account::AccountSession;
use crate::error::EngineError;
use crate::sessions::SessionLane;

/// How long one wait lasts. The cycle after it reads what the wait does not report, which is
/// everything outside the watched mailboxes, and is how a connection that died without a word is
/// replaced.
const WATCH_SPAN: Duration = Duration::from_secs(5 * 60);

/// Refreshes that reports start begin at least this far apart. The first is immediate; a burst
/// after it is read together.
const REFRESH_SPACING: Duration = Duration::from_secs(2);

/// The same for the second mailbox. It is paced more slowly: on Gmail that mailbox is All Mail,
/// where a draft being written on another device arrives again with every save and removes its last
/// version, and finding what was removed means listing the whole mailbox.
const EXTRA_REFRESH_SPACING: Duration = Duration::from_secs(10);

impl Engine {
    /// Waits for news of the Inbox on the background connection, which the next cycle uses, and of
    /// a second mailbox on a connection of its own. Cancelling `stop` ends both waits with their
    /// connections still good.
    pub(crate) async fn watch_account(
        &self,
        account_id: &AccountId,
        compare: bool,
        stop: &CancellationToken,
    ) -> Result<MailboxWatchOutcome, EngineError> {
        let account = self.require_account(account_id).await?;
        let mailboxes = self.0.background_store.get_mailboxes(account_id).await?;

        let Some(targets) = watch_targets(&mailboxes) else {
            return Ok(MailboxWatchOutcome::Unavailable);
        };
        let mut session = self.session(&account, SessionLane::Background).await?;

        if !session.scope().session.capabilities().contains("IDLE") {
            return Ok(session.finish(Ok(MailboxWatchOutcome::Unavailable)).await?);
        }

        let ended = watch_together(
            stop,
            |stop| {
                watch_on(
                    &mut session,
                    &targets.primary,
                    MailboxWatchOptions {
                        compare,
                        max: WATCH_SPAN,
                        refresh_spacing: REFRESH_SPACING,
                        stop,
                    },
                )
            },
            |stop| async {
                if let Some(extra) = &targets.extra {
                    // This one ending early changes nothing: it is tried again at the next wait.
                    let _ = self
                        .watch_beside(
                            &account,
                            extra,
                            MailboxWatchOptions {
                                compare,
                                max: WATCH_SPAN,
                                refresh_spacing: EXTRA_REFRESH_SPACING,
                                stop,
                            },
                        )
                        .await;
                }
            },
        )
        .await;

        Ok(session.finish(ended).await?)
    }

    async fn watch_beside(
        &self,
        account: &MailAccount,
        target: &WatchTarget,
        options: MailboxWatchOptions,
    ) -> Result<MailboxWatchOutcome, MailError> {
        let mut session = self.session(account, SessionLane::Watch).await?;
        let ended = watch_on(&mut session, target, options).await;

        session.finish(ended).await
    }
}

/// A refresh inside the wait takes the cache's turn, as a step of a pass does.
async fn watch_on(
    session: &mut AccountSession,
    target: &WatchTarget,
    options: MailboxWatchOptions,
) -> Result<MailboxWatchOutcome, MailError> {
    watch_for_news(&mut session.scope_taking_turns(), target, options).await
}
