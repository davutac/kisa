//! Checking that the cache still matches the server's own counts.

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::Uid;
use crate::session::{ImapMailbox, MailboxSearch, MailboxState};
use crate::store::{LabelCursorUpdate, MailboxCounts, MailboxProgress, ThreadChanges};
use crate::sync::scope::without_arrivals;
use crate::sync::skeleton::store_skeleton;
use crate::sync::{SKELETON_BATCH_SIZE, SyncScope, merge_thread_changes};

/// Missing copies fetched per pass, which holds the cache's turn meanwhile.
const FETCH_LIMIT: usize = SKELETON_BATCH_SIZE;

/// What an account's passes remember about drift between them, for one run of the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriftMemory {
    /// Mailboxes whose flags are being read again because of drift.
    rereading: HashSet<String>,
    /// Counts a finished repair left disagreeing with a server that had not changed. Such a count
    /// is the server's own arithmetic (an unread count that is not exact, a message Kisa cannot
    /// identify), and comparing it again would repair the same mailbox on every pass.
    unreconciled: HashSet<(Count, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Count {
    Copies,
    Unread,
}

impl DriftMemory {
    /// Whether a count of this mailbox is no longer compared.
    pub fn has_unreconciled(&self, path: &str) -> bool {
        [Count::Copies, Count::Unread]
            .into_iter()
            .any(|count| self.is_unreconciled(count, path))
    }

    fn is_unreconciled(&self, count: Count, path: &str) -> bool {
        self.unreconciled.contains(&(count, path.to_owned()))
    }

    fn differs_in_copies(&self, path: &str, cached: MailboxCounts, server: &MailboxState) -> bool {
        cached.copies != server.messages && !self.is_unreconciled(Count::Copies, path)
    }

    fn differs_in_unread(&self, path: &str, cached: MailboxCounts, server: &MailboxState) -> bool {
        server.unseen.is_some_and(|unseen| cached.unread != unseen)
            && !self.is_unreconciled(Count::Unread, path)
    }
}

fn is_same_state(first: &MailboxState, second: &MailboxState) -> bool {
    first.uid_validity == second.uid_validity
        && first.uid_next == second.uid_next
        && first.messages == second.messages
        && first.unseen == second.unseen
        && first.highest_modseq == second.highest_modseq
}

/// Holds what a mailbox has cached against the server's own counts of its messages and of the
/// unread ones, and repairs a difference. A pass applies what the server says changed; nothing
/// else would notice a copy the cache lost or kept, or a flag it has wrong, since the server sees
/// no change to report. The counts come with the `STATUS` the pass sends anyway.
///
/// The pass's `STATUS` is older than its fetches, so a difference is acted on only if a second
/// `STATUS` says the server has not moved meanwhile. Otherwise the next pass looks again.
///
/// - A different number of copies: the server's UIDs are listed once, cached copies it lacks are
///   dropped, and missing ones are fetched, a batch a pass. They are old mail the cache lost, so
///   they are not announced.
/// - A different number unread: the flags of every cached copy are read again by the label reread,
///   a slice a step, between the cycle's other work, so the cache's turn is never held for a whole
///   mailbox.
///
/// A count that still disagrees after its repair is not compared again in this run: see
/// [`DriftMemory`].
pub(super) async fn check_drift(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    status: &MailboxState,
) -> Result<ThreadChanges, MailError> {
    // Taken for the length of the check; nothing below reads it from the scope.
    let Some(memory) = scope.drift.take() else {
        return Ok(ThreadChanges::default());
    };
    let changes = compare(scope, mailbox, status, memory).await;
    scope.drift = Some(memory);

    changes
}

async fn compare(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    status: &MailboxState,
    memory: &mut DriftMemory,
) -> Result<ThreadChanges, MailError> {
    let store = scope.store;
    let path = mailbox.path.as_str();

    // Counts say nothing until every message is cached, and a reread under way is already the
    // repair.
    let is_comparable = store
        .get_mailboxes(&scope.account_id)
        .await?
        .iter()
        .any(|record| {
            record.path == path && record.skeleton_floor == Some(1) && record.label_cursor.is_none()
        });

    if !is_comparable {
        return Ok(ThreadChanges::default());
    }

    let cached = store.mailbox_counts(&scope.account_id, path).await?;
    let copies_differ = memory.differs_in_copies(path, cached, status);

    if !copies_differ && !memory.differs_in_unread(path, cached, status) {
        memory.rereading.remove(path);

        return Ok(ThreadChanges::default());
    }

    if !is_same_state(status, &scope.session.status(path).await?) {
        return Ok(ThreadChanges::default());
    }

    tracing::warn!(
        role = mailbox.role.as_str(),
        cached_copies = cached.copies,
        cached_unread = cached.unread,
        server_copies = status.messages,
        server_unread = status.unseen,
        "the mail cache differs from the server in a mailbox"
    );

    let mut results = Vec::new();
    let mut counts = cached;

    if copies_differ {
        let (changes, whole) = repair_copies(scope, mailbox, status).await?;
        results = changes;
        counts = store.mailbox_counts(&scope.account_id, path).await?;

        if counts.copies != status.messages {
            // More was missing than a pass fetches, and the next pass goes on. Or the whole
            // listing was applied and the count still differs: a message that cannot be cached,
            // which no repair will change.
            if whole {
                memory.unreconciled.insert((Count::Copies, path.to_owned()));
            }

            // The unread count means nothing while copies are missing.
            return Ok(merge_thread_changes(results));
        }
    }

    if !memory.differs_in_unread(path, counts, status) {
        memory.rereading.remove(path);
    } else if memory.rereading.remove(path) {
        memory.unreconciled.insert((Count::Unread, path.to_owned()));
    } else {
        memory.rereading.insert(path.to_owned());
        results.push(
            store
                .apply_location_changes(
                    &scope.account_id,
                    path,
                    Vec::new(),
                    MailboxProgress {
                        label_cursor: LabelCursorUpdate::Set(status.uid_next),
                        ..MailboxProgress::default()
                    },
                )
                .await?,
        );
    }

    Ok(merge_thread_changes(results))
}

/// Drops cached copies the server lacks and fetches the ones the cache lacks, up to a batch. Says
/// whether that was the whole difference.
async fn repair_copies(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    status: &MailboxState,
) -> Result<(Vec<ThreadChanges>, bool), MailError> {
    let store = scope.store;
    let path = mailbox.path.as_str();
    let listed = scope
        .session
        .search(path, status.uid_validity, &MailboxSearch::All)
        .await?;
    let copies = store.location_uids(&scope.account_id, path, None).await?;

    let present: HashSet<Uid> = listed.iter().copied().collect();
    let known: HashSet<Uid> = copies.iter().copied().collect();
    let extra: Vec<Uid> = copies
        .into_iter()
        .filter(|uid| !present.contains(uid))
        .collect();
    let missing: Vec<Uid> = listed
        .into_iter()
        .filter(|uid| !known.contains(uid))
        .collect();
    let mut results = Vec::new();

    if !extra.is_empty() {
        results.push(
            store
                .remove_locations(&scope.account_id, path, extra)
                .await?,
        );
    }

    if !missing.is_empty() {
        let newest = &missing[missing.len().saturating_sub(FETCH_LIMIT)..];
        let fields = scope.dialect.skeleton_fields();
        let stored =
            store_skeleton(scope, mailbox, status.uid_validity, newest, None, &fields).await?;
        results.push(without_arrivals(stored));
    }

    Ok((results, missing.len() <= FETCH_LIMIT))
}
