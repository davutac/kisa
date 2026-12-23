//! Bringing one mailbox's cached copies up to date.

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::Uid;
use crate::session::{ImapMailbox, MailboxSearch, MailboxState, UidSelection};
use crate::store::{MailboxProgress, MailboxRecord, ThreadChanges};
use crate::sync::drift::check_drift;
use crate::sync::flags::{CachedRange, reread_flags};
use crate::sync::metadata::{change_fields, to_location_changes};
use crate::sync::scope::settle;
use crate::sync::skeleton::{arrival_fields, store_skeleton};
use crate::sync::{SKELETON_BATCH_SIZE, SyncScope};

/// How much is read again where no mod-sequence says which flags changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlagReread {
    /// After the user's own change, which reads back the copies it touched.
    #[default]
    None,
    /// The newest copies alone.
    Newest,
    /// The newest copies and the next slice of the older ones: the background pass.
    All,
}

#[derive(Clone, Debug, Default)]
pub struct MailboxSync {
    /// Check the mailbox for drift afterwards, where the scope has a memory of it: the background
    /// pass only.
    pub check_drift: bool,
    pub reread_flags: FlagReread,
    /// The mailbox's `STATUS`, when the caller has just asked for it.
    pub status: Option<MailboxState>,
}

/// Brings one mailbox's cached copies up to date: new mail at or above the stored UIDNEXT, flag
/// and label changes, and copies that are gone. Mail below the skeleton floor is left to the walk.
///
/// With CONDSTORE, changes since the stored mod-sequence are fetched. Without it, a bounded part
/// of the cache is read again: see [`FlagReread`].
///
/// Each step saves what it read before the next asks the server anything, so a failure part way
/// leaves mail cached that the result never mentions: see
/// [`SyncObserver::salvaged`](super::SyncObserver::salvaged).
pub async fn sync_mailbox(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    cached: Option<&MailboxRecord>,
    options: MailboxSync,
) -> Result<ThreadChanges, MailError> {
    let status = match options.status.clone() {
        Some(status) => status,
        None => scope.session.status(&mailbox.path).await?,
    };
    let known = cached
        .filter(|cached| cached.uid_validity == Some(status.uid_validity))
        .and_then(|cached| Some((cached, cached.uid_next?)));

    let Some((cached, uid_next)) = known else {
        // Nothing usable is cached: the walk starts from the newest message.
        return scope
            .store
            .reset_mailbox(
                &scope.account_id,
                &mailbox.path,
                MailboxProgress {
                    highest_modseq: status.highest_modseq,
                    message_count: Some(status.messages),
                    skeleton_floor: Some(status.uid_next),
                    uid_next: Some(status.uid_next),
                    uid_validity: Some(status.uid_validity),
                    ..MailboxProgress::default()
                },
            )
            .await;
    };

    let mut catch_up = CatchUp {
        mailbox,
        cached,
        cached_uid_next: uid_next,
        status: &status,
        saved: Vec::new(),
    };
    let ended = catch_up.run(scope, &options).await;

    settle(scope.observer, catch_up.saved, ended).await
}

/// One mailbox being caught up, and what each finished step saved.
struct CatchUp<'a> {
    mailbox: &'a ImapMailbox,
    cached: &'a MailboxRecord,
    cached_uid_next: Uid,
    status: &'a MailboxState,
    saved: Vec<ThreadChanges>,
}

impl CatchUp<'_> {
    async fn run(
        &mut self,
        scope: &mut SyncScope<'_>,
        options: &MailboxSync,
    ) -> Result<(), MailError> {
        let status = self.status;
        let arrivals = if status.uid_next > self.cached_uid_next {
            self.read_new_mail(scope).await?
        } else {
            0
        };

        self.read_changes(scope, options.reread_flags).await?;
        self.drop_vanished(scope, arrivals).await?;

        let progress = MailboxProgress {
            highest_modseq: status.highest_modseq,
            message_count: Some(status.messages),
            uid_next: Some(status.uid_next),
            ..MailboxProgress::default()
        };
        self.saved.push(
            scope
                .store
                .apply_location_changes(&scope.account_id, &self.mailbox.path, Vec::new(), progress)
                .await?,
        );

        if options.check_drift {
            self.saved
                .push(check_drift(scope, self.mailbox, status).await?);
        }

        Ok(())
    }

    /// Caches mail above the saved UIDNEXT and returns how much the server has there.
    async fn read_new_mail(&mut self, scope: &mut SyncScope<'_>) -> Result<usize, MailError> {
        let store = scope.store;
        let path = self.mailbox.path.as_str();
        let uid_validity = self.status.uid_validity;
        let from = self.cached_uid_next;
        let search = MailboxSearch::UidRange {
            from,
            to: self.status.uid_next - 1,
        };
        // `n:*` always returns the newest message, even below n.
        let mut new_uids = scope.session.search(path, uid_validity, &search).await?;
        new_uids.retain(|&uid| uid >= from);

        // A pass cut short after caching new mail saved no progress for it, so the saved count
        // does not cover those copies. This search lists their range, and a copy it does not
        // return has left the server.
        let listed: HashSet<Uid> = new_uids.iter().copied().collect();
        let mut left = store
            .location_uids(&scope.account_id, path, Some(from))
            .await?;
        left.retain(|uid| *uid < self.status.uid_next && !listed.contains(uid));

        if !left.is_empty() {
            self.saved.push(
                store
                    .remove_locations(&scope.account_id, path, left)
                    .await?,
            );
        }

        let fields = arrival_fields(scope.dialect.skeleton_fields());

        for uids in new_uids.chunks(SKELETON_BATCH_SIZE) {
            self.saved.push(
                store_skeleton(scope, self.mailbox, uid_validity, uids, None, &fields).await?,
            );
        }

        Ok(new_uids.len())
    }

    /// Reads flag and label changes of the copies cached before this pass.
    async fn read_changes(
        &mut self,
        scope: &mut SyncScope<'_>,
        extent: FlagReread,
    ) -> Result<(), MailError> {
        let uid_next = self.cached_uid_next;
        let floor = self.cached.skeleton_floor.unwrap_or(uid_next);

        let Some(highest_modseq) = self.status.highest_modseq else {
            let range = CachedRange {
                flag_cursor: self.cached.flag_cursor,
                skeleton_floor: self.cached.skeleton_floor,
                uid_next,
                uid_validity: self.status.uid_validity,
            };
            self.saved
                .push(reread_flags(scope, self.mailbox, range, extent).await?);

            return Ok(());
        };

        if let Some(since) = self.cached.highest_modseq
            && highest_modseq > since
            && floor < uid_next
        {
            let changed = scope
                .session
                .fetch(
                    &self.mailbox.path,
                    self.status.uid_validity,
                    &UidSelection::Range {
                        from: floor,
                        to: Some(uid_next - 1),
                    },
                    &change_fields(scope.dialect),
                    Some(since),
                )
                .await?;

            self.saved.push(
                scope
                    .store
                    .apply_location_changes(
                        &scope.account_id,
                        &self.mailbox.path,
                        to_location_changes(scope.dialect, self.mailbox, &changed),
                        MailboxProgress::default(),
                    )
                    .await?,
            );
        }

        Ok(())
    }

    /// Without QRESYNC an expunge is silent. Below the saved UIDNEXT a count lower than expected is
    /// the only sign, and only then is the full UID list compared with the cache. The saved count
    /// covers no copy at or above the saved UIDNEXT; those were compared with the search for new
    /// mail.
    async fn drop_vanished(
        &mut self,
        scope: &mut SyncScope<'_>,
        arrivals: usize,
    ) -> Result<(), MailError> {
        let count = self.cached.message_count.unwrap_or(self.status.messages);

        if self.status.messages as usize >= count as usize + arrivals {
            return Ok(());
        }

        let store = scope.store;
        let path = self.mailbox.path.as_str();
        let present: HashSet<Uid> = scope
            .session
            .search(path, self.status.uid_validity, &MailboxSearch::All)
            .await?
            .into_iter()
            .collect();
        let mut vanished = store.location_uids(&scope.account_id, path, None).await?;
        vanished.retain(|uid| !present.contains(uid));

        self.saved.push(
            store
                .remove_locations(&scope.account_id, path, vanished)
                .await?,
        );

        Ok(())
    }
}
