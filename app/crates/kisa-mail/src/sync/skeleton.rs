//! The walk that caches every message's metadata, newest first.

use kisa_text::otp::OTP_TOKEN_HEADER;

use crate::errors::MailError;
use crate::ids::{Uid, UidValidity};
use crate::session::{FetchFields, HeaderFields, ImapMailbox, MailboxSearch, UidSelection};
use crate::store::{MailboxBatch, MailboxProgress, ThreadChanges};
use crate::sync::metadata::to_location;
use crate::sync::scope::without_arrivals;
use crate::sync::{
    SyncScope, by_mailbox_priority, merge_thread_changes, to_imap_mailbox, to_message_metadata,
};

/// Messages per skeleton fetch and per transaction.
pub const SKELETON_BATCH_SIZE: usize = 500;

/// UIDs the walk first searches for a batch.
const INITIAL_WINDOW: Uid = 2000;

/// A new-mail notification needs the code header before bodies download. The dialect's threading
/// fields are kept, and backfills are left alone.
pub(super) fn arrival_fields(mut fields: FetchFields) -> FetchFields {
    match &mut fields.headers {
        HeaderFields::All => {}
        HeaderFields::Named(names) => names.push(OTP_TOKEN_HEADER.into()),
        HeaderFields::None => fields.headers = HeaderFields::Named(vec![OTP_TOKEN_HEADER.into()]),
    }

    fields
}

/// Fetches skeleton metadata for UIDs and commits it, with the walk's new floor when it is the
/// walk's.
pub(super) async fn store_skeleton(
    scope: &mut SyncScope<'_>,
    mailbox: &ImapMailbox,
    uid_validity: UidValidity,
    uids: &[Uid],
    skeleton_floor: Option<Uid>,
    fields: &FetchFields,
) -> Result<ThreadChanges, MailError> {
    // The last window of a walk can be empty: its floor is still saved.
    let fetched = if uids.is_empty() {
        Vec::new()
    } else {
        scope
            .session
            .fetch(
                &mailbox.path,
                uid_validity,
                &UidSelection::Uids(uids.to_vec()),
                fields,
                None,
            )
            .await?
    };

    let mut locations = Vec::with_capacity(fetched.len());
    let mut messages = Vec::with_capacity(fetched.len());

    for message in &fetched {
        if let Some(identity) = scope.dialect.identify(message) {
            locations.push(to_location(scope.dialect, mailbox, &identity, message));
            messages.push(to_message_metadata(message, identity, &fields.headers));
        }
    }

    scope
        .store
        .apply_mailbox_batch(
            &scope.account_id,
            MailboxBatch {
                locations,
                messages,
                path: mailbox.path.clone(),
                progress: MailboxProgress {
                    skeleton_floor,
                    ..MailboxProgress::default()
                },
                uid_validity,
            },
        )
        .await
}

struct NextBatch {
    floor: Uid,
    uids: Vec<Uid>,
}

/// The next batch of UIDs below `floor`, newest first. UIDs are sparse, so the search window
/// widens until it holds a full batch or reaches UID 1.
async fn next_batch(
    scope: &mut SyncScope<'_>,
    path: &str,
    uid_validity: UidValidity,
    floor: Uid,
) -> Result<NextBatch, MailError> {
    let mut window = INITIAL_WINDOW;

    loop {
        let from = floor.saturating_sub(window).max(1);
        let search = MailboxSearch::UidRange {
            from,
            to: floor - 1,
        };
        let mut below = scope.session.search(path, uid_validity, &search).await?;
        below.retain(|&uid| uid < floor);

        if below.len() >= SKELETON_BATCH_SIZE || from == 1 {
            let reached_bottom = from == 1 && below.len() <= SKELETON_BATCH_SIZE;
            let uids = below.split_off(below.len().saturating_sub(SKELETON_BATCH_SIZE));

            return Ok(NextBatch {
                floor: match uids.first() {
                    Some(&lowest) if !reached_bottom => lowest,
                    _ => 1,
                },
                uids,
            });
        }

        window = window.saturating_mul(4);
    }
}

/// Moves the skeleton of the highest-priority unfinished mailbox down by one batch. `None` when
/// every synced mailbox is complete.
pub async fn skeleton_step(scope: &mut SyncScope<'_>) -> Result<Option<ThreadChanges>, MailError> {
    let next = scope
        .store
        .get_mailboxes(&scope.account_id)
        .await?
        .into_iter()
        .filter(|record| record.synced)
        .filter_map(|record| {
            let floor = record.skeleton_floor.filter(|&floor| floor > 1)?;

            Some((record.uid_validity?, floor, record))
        })
        .min_by(|(.., left), (.., right)| {
            by_mailbox_priority((left.role, &left.path), (right.role, &right.path))
        });

    let Some((uid_validity, floor, record)) = next else {
        return Ok(None);
    };

    let batch = next_batch(scope, &record.path, uid_validity, floor).await?;
    let fields = scope.dialect.skeleton_fields();
    let mut results = vec![
        store_skeleton(
            scope,
            &to_imap_mailbox(&record),
            uid_validity,
            &batch.uids,
            Some(batch.floor),
            &fields,
        )
        .await?,
    ];

    if batch.floor == 1 {
        // Finishing a walk is the first moment a message without any copy is known to be gone
        // rather than not reached yet.
        results.push(scope.store.collect_orphans(&scope.account_id).await?);
    }

    Ok(Some(without_arrivals(merge_thread_changes(results))))
}
