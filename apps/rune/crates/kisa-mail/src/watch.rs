//! Waiting for the server to say that something happened.

use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::errors::MailError;
use crate::ids::MailboxRole;
use crate::session::{MailboxState, WatchOptions, WatchOutcome};
use crate::store::{MailboxRecord, ThreadChanges};
use crate::sync::{FlagReread, MailboxSync, SyncScope, sync_mailbox, to_imap_mailbox};

/// How a wait for a mailbox's news ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailboxWatchOutcome {
    /// Mail the last pass did not cache is already on the server, so nothing was waited for.
    Ahead,
    /// Mail arrived during the wait.
    Arrived,
    /// The wait ran its length, or was asked to stop.
    Quiet,
    /// This mailbox cannot be waited on (no IDLE, or no such mailbox).
    Unavailable,
}

/// What mail arriving in a watched mailbox does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrivals {
    /// Ends the wait so the caller runs a pass, which also fetches the mail's text.
    Pass,
    /// Caches it in place like any other change, and the wait goes on.
    Refresh,
}

/// One mailbox an account waits on, and what its news is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchTarget {
    pub arrivals: Arrivals,
    /// The synced mailbox the reports are about: the watched one, or All Mail for Gmail's Inbox,
    /// which the dialect does not sync by itself.
    pub cached_path: Option<String>,
    /// The mailbox the connection waits in.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchTargets {
    /// A second mailbox waited on beside the Inbox, on its own connection.
    pub extra: Option<WatchTarget>,
    pub primary: WatchTarget,
}

/// Which mailboxes an account waits on. `IDLE` reports on one mailbox per connection, so this is
/// the Inbox and at most one more:
///
/// - Where the Inbox is synced (every provider but Gmail), Sent beside it, so mail sent from
///   another device shows when it is sent.
/// - On Gmail, where the dialect syncs All Mail, All Mail beside the Inbox. All Mail sees every
///   arrival and every flag change in the account; the Inbox sees mail leaving it, which in All
///   Mail is only a label changing.
///
/// Only the Inbox's arrivals start a pass. What arrives in the other mailbox is cached in place:
/// Kisa's own sent copies land there, and so does every save of a draft being written on another
/// device.
pub fn watch_targets(mailboxes: &[MailboxRecord]) -> Option<WatchTargets> {
    let inbox = mailboxes
        .iter()
        .find(|mailbox| mailbox.role == MailboxRole::Inbox && mailbox.selectable)?;
    let beside_role = if inbox.synced {
        MailboxRole::Sent
    } else {
        MailboxRole::All
    };
    let beside = mailboxes
        .iter()
        .find(|mailbox| mailbox.role == beside_role && mailbox.synced && mailbox.selectable)
        .map(|mailbox| mailbox.path.clone());

    Some(WatchTargets {
        primary: WatchTarget {
            arrivals: Arrivals::Pass,
            cached_path: if inbox.synced {
                Some(inbox.path.clone())
            } else {
                beside.clone()
            },
            path: inbox.path.clone(),
        },
        extra: beside.map(|path| WatchTarget {
            arrivals: Arrivals::Refresh,
            cached_path: Some(path.clone()),
            path,
        }),
    })
}

#[derive(Clone, Debug)]
pub struct MailboxWatchOptions {
    /// Compare the server with the cache before the first wait. Left out right after that
    /// comparison started a pass, so a server whose answers never settle gets one pass and then a
    /// real wait.
    pub compare: bool,
    pub max: Duration,
    /// Refreshes begin at least this far apart, however often the server reports.
    pub refresh_spacing: Duration,
    /// Cancelled to end the wait, leaving the connection ready for a pass.
    pub stop: CancellationToken,
}

fn has_new_mail(state: &MailboxState, cached: &MailboxRecord) -> bool {
    cached.uid_validity != Some(state.uid_validity) || cached.uid_next != Some(state.uid_next)
}

/// Brings one mailbox's cached copies up to date, the way a pass does for each mailbox in turn.
/// Without mod-sequences only the newest copies' flags are read again: what a server reports as
/// changed is nearly always recent.
async fn refresh_mailbox(
    scope: &mut SyncScope<'_>,
    path: &str,
) -> Result<ThreadChanges, MailError> {
    let records = scope.store.get_mailboxes(&scope.account_id).await?;

    let Some(cached) = records.iter().find(|record| record.path == path) else {
        return Ok(ThreadChanges::default());
    };
    let options = MailboxSync {
        reread_flags: FlagReread::Newest,
        ..MailboxSync::default()
    };

    sync_mailbox(scope, &to_imap_mailbox(cached), Some(cached), options).await
}

/// What a wait learned.
#[derive(Clone, Copy)]
enum Report {
    /// Mail the cache lacks is on the server already.
    Ahead,
    Watched(WatchOutcome),
}

/// What a report means for a target.
enum Answer {
    /// The wait ends.
    End(MailboxWatchOutcome),
    /// Its cache is refreshed.
    Refresh,
}

fn answer_to(target: &WatchTarget, report: Report, has_cache: bool) -> Answer {
    let ends_for_a_pass = target.arrivals == Arrivals::Pass;

    match report {
        Report::Watched(WatchOutcome::Quiet) => Answer::End(MailboxWatchOutcome::Quiet),
        Report::Ahead if ends_for_a_pass => Answer::End(MailboxWatchOutcome::Ahead),
        Report::Watched(WatchOutcome::Arrived) if ends_for_a_pass => {
            Answer::End(MailboxWatchOutcome::Arrived)
        }
        _ if has_cache => Answer::Refresh,
        // Nothing here to refresh: a pass reads the account instead.
        _ if ends_for_a_pass => Answer::End(MailboxWatchOutcome::Arrived),
        _ => Answer::End(MailboxWatchOutcome::Unavailable),
    }
}

/// Waits for the server to report on one mailbox, so what happens there reaches the cache when it
/// happens rather than at the next pass.
///
/// - Mail arriving ends the wait where the target says so: the caller runs a pass, which also
///   fetches the new mail's text.
/// - Everything else (mail leaving, flags changing: read elsewhere, archived on a phone) is
///   answered here with a refresh of that one mailbox, and the wait goes on. A server reports
///   Kisa's own changes on its other connection the same way; those are already cached, so their
///   refresh writes nothing. It takes the cache's turn first, so it never reads the cache halfway
///   through such a change. The scope's observer is told what each refresh changed.
///
/// A pass or refresh reads the server and the wait begins a moment later; mail that lands in
/// between is reported by neither. So each wait first compares the server with the cache.
pub async fn watch_for_news(
    scope: &mut SyncScope<'_>,
    target: &WatchTarget,
    options: MailboxWatchOptions,
) -> Result<MailboxWatchOutcome, MailError> {
    let MailboxWatchOptions {
        mut compare,
        max,
        refresh_spacing,
        stop,
    } = options;

    if !scope.session.capabilities().contains("IDLE") {
        return Ok(MailboxWatchOutcome::Unavailable);
    }

    let deadline = Instant::now() + max;
    let mut next_refresh = Instant::now();

    loop {
        let mailboxes = scope.store.get_mailboxes(&scope.account_id).await?;

        if !mailboxes
            .iter()
            .any(|mailbox| mailbox.path == target.path && mailbox.selectable)
        {
            return Ok(MailboxWatchOutcome::Unavailable);
        }

        let cached = mailboxes
            .iter()
            .find(|mailbox| Some(&mailbox.path) == target.cached_path.as_ref() && mailbox.synced);
        let remaining = deadline.saturating_duration_since(Instant::now());

        if remaining.is_zero() || stop.is_cancelled() {
            return Ok(MailboxWatchOutcome::Quiet);
        }

        let is_ahead = match cached {
            Some(cached) if compare => {
                has_new_mail(&scope.session.status(&cached.path).await?, cached)
            }
            _ => false,
        };
        compare = true;

        let report = if is_ahead {
            Report::Ahead
        } else {
            let wait = WatchOptions {
                max: remaining,
                stop: stop.clone(),
            };

            Report::Watched(scope.session.watch(&target.path, wait).await?)
        };

        let path = match (answer_to(target, report, cached.is_some()), cached) {
            (Answer::End(outcome), _) => return Ok(outcome),
            (Answer::Refresh, Some(cached)) => &cached.path,
            (Answer::Refresh, None) => return Ok(MailboxWatchOutcome::Unavailable),
        };

        // What is left of the spacing between refreshes, unless the wait is asked to stop.
        tokio::select! {
            biased;
            () = stop.cancelled() => return Ok(MailboxWatchOutcome::Quiet),
            () = tokio::time::sleep_until(next_refresh) => {}
        }

        let changes = {
            let _turn = scope.take_turn().await;

            refresh_mailbox(scope, path).await?
        };
        next_refresh = Instant::now() + refresh_spacing;
        let has_arrivals = !changes.arrived.is_empty();

        if let Some(observer) = scope.observer {
            observer.refreshed(scope, changes).await?;
        }

        if target.arrivals == Arrivals::Pass && has_arrivals {
            // The refresh was the first to see new mail, and cached it.
            return Ok(MailboxWatchOutcome::Arrived);
        }
    }
}

/// Runs the Inbox's wait with the one beside it. The Inbox's wait decides everything: its outcome
/// is the outcome, and its failure the failure, so an account whose extra wait cannot run behaves
/// exactly as if it had none. An account without one passes a future that is ready at once.
///
/// The extra wait lives as long as the Inbox's. When that ends the extra one is asked to stop,
/// through the token both are given, and is waited for: dropped instead, it would lose its
/// connection, when all the next pass needs is for it to finish. One that fails or cannot run ends
/// alone and is tried again at the next wait.
///
/// Cancelling `stop` asks both to end. Dropping this drops both.
pub async fn watch_together<P: Future, B: Future>(
    stop: &CancellationToken,
    primary: impl FnOnce(CancellationToken) -> P,
    beside: impl FnOnce(CancellationToken) -> B,
) -> P::Output {
    let halt = stop.child_token();
    let primary = primary(halt.clone());
    let beside = beside(halt.clone());

    let (ended, _) = tokio::join!(
        async {
            let ended = primary.await;
            halt.cancel();

            ended
        },
        beside
    );

    ended
}
