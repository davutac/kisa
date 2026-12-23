//! The check a background pass makes that the cache still matches the server: its copies of a
//! mailbox against the server's message count, and its unread copies against the server's unread
//! count.

use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::{DriftMemory, sync_account};

use crate::support::harness::{
    ALL_MAIL, Account, ICLOUD_MAILBOXES, account_id, generic_message, gmail_message, with_flags,
};

async fn pass(account: &mut Account, drift: &mut DriftMemory) -> ThreadChanges {
    let mut scope = account.scope();
    scope.drift = Some(drift);

    sync_account(&mut scope).await.expect("the pass ends")
}

/// An Inbox of two read messages at UIDs 1 and 3, synced, with a memory for the passes that
/// follow.
async fn synced_inbox() -> (Account, DriftMemory) {
    let mut account = Account::icloud();
    account.server.deliver("INBOX", generic_message("first"));
    account.server.skip_uids("INBOX", 1);
    account.server.deliver("INBOX", generic_message("second"));
    account.sync_fully().await;

    (account, DriftMemory::default())
}

/// A copy the cache holds and the server does not, at an unused UID.
fn add_ghost_copy(account: &Account) {
    account.store.add_ghost_copy(&account_id(), "INBOX", 1, 2);
}

/// Whether a reread of the Inbox's flags is under way.
fn is_rereading(account: &Account) -> bool {
    account
        .label_cursors()
        .iter()
        .any(|(path, _)| path == "INBOX")
}

#[tokio::test]
async fn asks_the_server_nothing_more_while_the_counts_agree() {
    let (mut account, mut drift) = synced_inbox().await;
    let calls = account.server.calls().len();
    let statuses = account.server.statuses().len();

    pass(&mut account, &mut drift).await;

    assert_eq!(account.server.calls().len(), calls);
    assert_eq!(
        account.server.statuses().len(),
        statuses + ICLOUD_MAILBOXES.len()
    );
}

// Without this, a count on the cache's side that was always zero would pass every other test here.
#[tokio::test]
async fn finds_nothing_to_repair_in_a_mailbox_with_unread_mail_it_has_cached() {
    let (mut account, mut drift) = synced_inbox().await;
    let unread = with_flags(generic_message("unread"), &[]);
    account.server.deliver("INBOX", unread);
    pass(&mut account, &mut drift).await;
    let calls = account.server.calls().len();

    pass(&mut account, &mut drift).await;

    assert_eq!(account.unread_threads(), 1);
    assert!(!is_rereading(&account));
    assert!(!drift.has_unreconciled("INBOX"));
    assert_eq!(account.server.calls().len(), calls);
}

#[tokio::test]
async fn drops_a_copy_the_server_does_not_have() {
    let (mut account, mut drift) = synced_inbox().await;
    add_ghost_copy(&account);

    pass(&mut account, &mut drift).await;

    assert_eq!(account.uids_in("INBOX"), [1, 3]);
}

// Old mail the cache lost, not mail that just arrived.
#[tokio::test]
async fn fetches_a_copy_the_cache_lost_without_announcing_it_as_new() {
    let (mut account, mut drift) = synced_inbox().await;
    account
        .store
        .lose_copies(&account_id(), "INBOX", |uid| uid == 3);

    let changes = pass(&mut account, &mut drift).await;

    assert_eq!(account.uids_in("INBOX"), [1, 3]);
    assert!(changes.arrived.is_empty());
}

#[tokio::test]
async fn reads_the_flags_again_a_slice_a_step_when_the_unread_count_differs() {
    let (mut account, mut drift) = synced_inbox().await;
    account.server.set_flags_unreported("INBOX", 1, &[]);

    pass(&mut account, &mut drift).await;
    // The pass only starts the reread: a whole mailbox's flags are not read while it holds the
    // cache's turn.
    assert_eq!(account.unread_threads(), 0);
    assert!(is_rereading(&account));

    account.relabel_fully().await.expect("the reread ends");
    assert_eq!(account.unread_threads(), 1);

    pass(&mut account, &mut drift).await;
    assert!(!is_rereading(&account));
}

// The pass's counts are older than its fetches. A difference only means something when the server
// stood still meanwhile.
#[tokio::test]
async fn waits_for_the_next_pass_when_the_server_changed_during_this_one() {
    let (mut account, mut drift) = synced_inbox().await;
    add_ghost_copy(&account);
    let mut inbox_statuses = 0;
    account.server.on_status(move |server, path| {
        if path == "INBOX" {
            inbox_statuses += 1;

            if inbox_statuses == 2 {
                server.deliver("INBOX", generic_message("third"));
            }
        }
    });

    pass(&mut account, &mut drift).await;
    assert_eq!(account.uids_in("INBOX"), [1, 2, 3]);

    account.server.clear_hooks();
    pass(&mut account, &mut drift).await;
    assert_eq!(account.uids_in("INBOX"), [1, 3, 4]);
}

// An unread count that is not exact would otherwise have every pass read the whole mailbox again.
#[tokio::test]
async fn stops_comparing_a_count_that_its_repair_could_not_reconcile() {
    let (mut account, mut drift) = synced_inbox().await;
    account.server.miscount_unseen(1);

    pass(&mut account, &mut drift).await;
    assert!(is_rereading(&account));
    account.relabel_fully().await.expect("the reread ends");

    pass(&mut account, &mut drift).await;
    assert!(!is_rereading(&account));
    assert!(drift.has_unreconciled("INBOX"));

    let fetches = account.server.fetches().len();
    pass(&mut account, &mut drift).await;
    assert!(!is_rereading(&account));
    assert_eq!(account.server.fetches().len(), fetches);
}

// A message the dialect cannot identify is never cached, so its mailbox always has one copy fewer
// than the server counts.
#[tokio::test]
async fn stops_comparing_the_copies_of_a_mailbox_with_a_message_it_cannot_cache() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("700", "700"));
    let mut unidentified = gmail_message("701", "701");
    unidentified.gmail_message_id = None;
    account.server.deliver(ALL_MAIL, unidentified);
    account.sync_fully().await;
    let mut drift = DriftMemory::default();

    pass(&mut account, &mut drift).await;
    assert!(drift.has_unreconciled(ALL_MAIL));

    let calls = account.server.calls().len();
    pass(&mut account, &mut drift).await;
    assert_eq!(account.server.calls().len(), calls);
}

// The unread count means nothing while copies are still missing: judged then, it would start a
// reread and afterwards be written off for good.
#[tokio::test]
async fn fetches_a_large_gap_over_several_passes_and_judges_the_unread_count_only_after() {
    let mut account = Account::icloud();

    for index in 0..620 {
        let message = with_flags(generic_message(&format!("m{index}")), &[]);
        account.server.deliver("INBOX", message);
    }

    account.sync_fully().await;
    let mut drift = DriftMemory::default();
    account
        .store
        .lose_copies(&account_id(), "INBOX", |uid| uid <= 600);

    pass(&mut account, &mut drift).await;
    assert_eq!(account.uids_in("INBOX").len(), 520);
    assert!(!is_rereading(&account));

    pass(&mut account, &mut drift).await;
    assert_eq!(account.uids_in("INBOX").len(), 620);
    assert!(!is_rereading(&account));
    assert!(!drift.has_unreconciled("INBOX"));
}

#[tokio::test]
async fn does_not_compare_counts_before_every_message_is_cached() {
    let (mut account, mut drift) = synced_inbox().await;
    add_ghost_copy(&account);
    account.store.set_skeleton_floor(&account_id(), "INBOX", 2);

    pass(&mut account, &mut drift).await;

    assert_eq!(account.uids_in("INBOX"), [1, 2, 3]);
}

// The refresh that answers a report from the server makes no such repair: `watch.rs` checks it.
