//! Reading the flags and labels of cached copies again.

use std::collections::HashSet;

use crate::errors::MailError;
use crate::ids::{Uid, UidValidity};
use crate::session::{ImapMailbox, UidSelection};
use crate::store::{MailboxProgress, ThreadChanges};
use crate::sync::metadata::{change_fields, to_location_changes};
use crate::sync::{FlagReread, SyncScope};

/// Without CONDSTORE nothing says which flags changed elsewhere, so a background pass reads them
/// again: the newest cached copies every time, and a slice of the older ones that moves down to
/// the skeleton floor and then starts over. `UID FETCH a:b (UID FLAGS)` reads no message content
/// and answers about 50 bytes a message (Thunderbird reads whole folders this way on such
/// servers), so a pass reads at most 2,500 copies, about 125 KB, per mailbox, and a mailbox of `n`
/// cached copies is read through in `ceil((n - 500) / 2000)` passes.
pub const FLAG_HEAD_SIZE: u32 = 500;
pub const FLAG_SLICE_SIZE: u32 = 2000;

/// What reading copies back found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RereadCopies {
    pub changes: ThreadChanges,
    /// False when the server did not return every copy, which means one has left the mailbox
    /// since it was cached.
    pub complete: bool,
}

/// Reads the flags and labels of cached copies from the server and caches what it answers: how a
/// change Kisa made itself reaches the cache, so the cache never holds what a command was only
/// meant to do.
pub async fn reread_copies(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    uid_validity: UidValidity,
    uids: &[Uid],
) -> Result<RereadCopies, MailError> {
    let fetched = scope
        .session
        .fetch(
            &mailbox.path,
            uid_validity,
            &UidSelection::Uids(uids.to_vec()),
            &change_fields(scope.dialect),
            None,
        )
        .await?;
    let returned: HashSet<Uid> = fetched.iter().map(|message| message.uid).collect();

    Ok(RereadCopies {
        changes: scope
            .store
            .apply_location_changes(
                &scope.account_id,
                &mailbox.path,
                to_location_changes(scope.dialect, mailbox, &fetched),
                MailboxProgress::default(),
            )
            .await?,
        complete: uids.iter().all(|uid| returned.contains(uid)),
    })
}

/// The cached copies whose flags are read again: those at or above `skeleton_floor` and below
/// `uid_next`.
pub(super) struct CachedRange {
    pub flag_cursor: Option<Uid>,
    pub skeleton_floor: Option<Uid>,
    pub uid_next: Uid,
    pub uid_validity: UidValidity,
}

/// Reads the flags of cached copies again on a server without mod-sequences: the newest
/// `FLAG_HEAD_SIZE`, then the next `FLAG_SLICE_SIZE` below the stored cursor, wrapping to the
/// newest once the oldest cached copy was read. Only UIDs the cache has are asked for. The cursor
/// is saved in the transaction that saves the slice, so a pass cut short repeats the slice rather
/// than skipping it, and only copies whose flags differ are written.
///
/// [`FlagReread::Newest`] reads the newest copies alone and leaves the cursor where it is: the
/// answer to a server saying something in the mailbox changed, which is nearly always recent mail.
pub(super) async fn reread_flags(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    cached: CachedRange,
    extent: FlagReread,
) -> Result<ThreadChanges, MailError> {
    let floor = cached.skeleton_floor.unwrap_or(cached.uid_next);

    if extent == FlagReread::None || floor >= cached.uid_next {
        return Ok(ThreadChanges::default());
    }

    let store = scope.store;
    let account_id = scope.account_id.clone();
    let path = mailbox.path.as_str();
    let window = |below, count| store.uid_window_start(&account_id, path, below, count);

    let Some(head_start) = window(cached.uid_next, FLAG_HEAD_SIZE).await? else {
        return Ok(ThreadChanges::default());
    };

    let fields = change_fields(scope.dialect);
    // Both ends included, so the last UID read is the one below `end`.
    let range = |start: Uid, end: Uid| UidSelection::Range {
        from: start.max(floor),
        to: Some(end.saturating_sub(1)),
    };
    let mut read = scope
        .session
        .fetch(
            path,
            cached.uid_validity,
            &range(head_start, cached.uid_next),
            &fields,
            None,
        )
        .await?;
    let mut progress = MailboxProgress::default();

    if extent == FlagReread::All {
        let mut slice_end = cached.flag_cursor.unwrap_or(head_start).min(head_start);
        let mut slice_start = window(slice_end, FLAG_SLICE_SIZE).await?;

        if slice_start.is_none() && slice_end < head_start {
            // The last slice reached the oldest cached copy: start over.
            slice_end = head_start;
            slice_start = window(head_start, FLAG_SLICE_SIZE).await?;
        }

        if let Some(start) = slice_start {
            read.extend(
                scope
                    .session
                    .fetch(
                        path,
                        cached.uid_validity,
                        &range(start, slice_end),
                        &fields,
                        None,
                    )
                    .await?,
            );
        }

        progress.flag_cursor = Some(slice_start.unwrap_or(head_start));
    }

    store
        .apply_location_changes(
            &account_id,
            path,
            to_location_changes(scope.dialect, mailbox, &read),
            progress,
        )
        .await
}
