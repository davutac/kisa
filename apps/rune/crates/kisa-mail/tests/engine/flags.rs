//! Flags changed by another client, on servers with and without CONDSTORE.

use kisa_mail::ids::Uid;
use kisa_mail::mutations::ThreadAction;
use kisa_mail::session::{FetchFields, UidSelection};
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::{FLAG_HEAD_SIZE, FLAG_SLICE_SIZE};

use crate::support::harness::{Account, account_id, ending, generic_message, with_flags};

/// An Outlook-like account whose Inbox holds `count` unread messages m1…
async fn outlook_inbox(count: Uid) -> Account {
    let mut account = Account::outlook();

    for index in 1..=count {
        let message = with_flags(generic_message(&format!("m{index}")), &[]);
        account.server.deliver("INBOX", message);
    }

    account.sync_fully().await;

    account
}

fn is_unread(account: &Account, uid: Uid) -> bool {
    let (_, thread) = account.ids(&format!("m{uid}"));

    account.thread(thread.as_str()).is_unread
}

/// The oldest copy is outside the newest `FLAG_HEAD_SIZE` and two full slices.
const LARGE_INBOX: Uid = FLAG_HEAD_SIZE + 2 * FLAG_SLICE_SIZE + 1;

/// Read by the second slice: below the first slice, above the oldest copy.
const SECOND_SLICE_UID: Uid = LARGE_INBOX - FLAG_HEAD_SIZE - FLAG_SLICE_SIZE - 1;

#[tokio::test]
async fn picks_up_a_message_read_in_another_client_on_the_next_pass() {
    let mut account = outlook_inbox(3).await;
    assert!(is_unread(&account, 2));
    account.server.forget_fetches();

    account.server.set_flags("INBOX", 2, &["\\Seen"]);
    let changes = account.pass().await.expect("the pass ends");

    assert!(!is_unread(&account, 2));
    assert_eq!(changes.changed, [account.ids("m2").1]);
    // Flags only: no Gmail fields asked of a server that is not Gmail.
    let asked: Vec<FetchFields> = account
        .server
        .fetches()
        .into_iter()
        .filter(|fetch| fetch.path == "INBOX")
        .map(|fetch| fetch.fields)
        .collect();
    assert_eq!(
        asked,
        [FetchFields {
            flags: true,
            ..FetchFields::default()
        }]
    );
}

#[tokio::test]
async fn writes_and_publishes_nothing_when_nothing_changed() {
    let mut account = Account::outlook();
    let server = account.server.clone();
    server.deliver("INBOX", with_flags(generic_message("a"), &[]));
    let recent = with_flags(generic_message("b"), &["\\Seen", "\\Recent"]);
    let recent = server.deliver("INBOX", recent);
    account.sync_fully().await;
    // `\Recent` is shown to one connection only; the next does not see it.
    server.set_flags("INBOX", recent, &["\\Seen"]);
    let writes = account.store.writes(&account_id());

    let quiet = account.pass().await;

    assert_eq!(quiet, Ok(ThreadChanges::default()));
    assert_eq!(account.store.writes(&account_id()), writes);

    server.set_flags("INBOX", 1, &["\\Seen"]);
    let changes = account.pass().await.expect("the pass ends");
    assert_eq!(changes.changed, [account.ids("a").1]);
    assert!(account.store.writes(&account_id()) > writes);
}

#[tokio::test]
async fn reaches_the_oldest_cached_copy_within_a_bounded_number_of_passes() {
    let mut account = outlook_inbox(LARGE_INBOX).await;
    account.server.set_flags("INBOX", 1, &["\\Seen"]);

    account.pass().await.expect("the pass ends");
    account.pass().await.expect("the pass ends");
    assert!(is_unread(&account, 1));

    account.pass().await.expect("the pass ends");
    assert!(!is_unread(&account, 1));
}

#[tokio::test]
async fn goes_on_after_a_restart_where_the_last_pass_stopped() {
    let mut account = outlook_inbox(LARGE_INBOX).await;
    account.pass().await.expect("the pass ends");

    account
        .server
        .set_flags("INBOX", SECOND_SLICE_UID, &["\\Seen"]);
    // A new connection reads the cursor back from the cache.
    let mut restarted = account.beside();
    restarted.pass().await.expect("the pass ends");

    assert!(!is_unread(&restarted, SECOND_SLICE_UID));
}

#[tokio::test]
async fn reads_a_slice_again_when_the_pass_reading_it_was_cut_short() {
    let mut account = outlook_inbox(LARGE_INBOX).await;
    account.pass().await.expect("the pass ends");
    account
        .server
        .set_flags("INBOX", SECOND_SLICE_UID, &["\\Seen"]);

    account.server.drop_fetch(|path, selection| {
        path == "INBOX"
            && matches!(selection, UidSelection::Range { from, to }
                if *from <= SECOND_SLICE_UID && to.is_none_or(|to| to >= SECOND_SLICE_UID))
    });
    assert_eq!(ending(&account.pass().await), "connection");
    assert!(is_unread(&account, SECOND_SLICE_UID));

    account.server.clear_hooks();
    account.pass().await.expect("the pass ends");
    assert!(!is_unread(&account, SECOND_SLICE_UID));
}

#[tokio::test]
async fn finds_a_deletion_even_when_a_new_message_arrived_in_the_same_pass() {
    let mut account = outlook_inbox(3).await;
    let (_, deleted) = account.ids("m2");

    account.server.expunge("INBOX", 2);
    let fourth = with_flags(generic_message("m4"), &[]);
    account.server.deliver("INBOX", fourth);
    let changes = account.pass().await.expect("the pass ends");

    assert!(account.by_subject("m2").is_none());
    assert_eq!(changes.removed, [deleted]);
    assert_eq!(changes.arrived, [account.ids("m4").0]);
}

#[tokio::test]
async fn leaves_flags_to_the_next_pass_after_the_users_own_change() {
    let mut account = outlook_inbox(3).await;
    account.server.forget_fetches();
    let (_, thread) = account.ids("m2");

    account
        .act(&thread, ThreadAction::Trash)
        .await
        .expect("it is trashed");

    // Only the moved copy is read, from Deleted Items.
    let paths: Vec<String> = account
        .server
        .fetches()
        .into_iter()
        .map(|fetch| fetch.path)
        .collect();
    assert_eq!(paths, ["Deleted Items"]);
}

#[tokio::test]
async fn with_condstore_asks_only_for_changes_since_the_stored_mod_sequence() {
    let mut account = Account::icloud();
    let message = with_flags(generic_message("m1"), &[]);
    account.server.deliver("INBOX", message);
    account.sync_fully().await;
    account.server.forget_fetches();

    account.pass().await.expect("the pass ends");
    assert_eq!(account.server.fetches(), []);

    account.server.set_flags("INBOX", 1, &["\\Seen"]);
    account.pass().await.expect("the pass ends");
    let fetches = account.server.fetches();
    let [fetch] = fetches.as_slice() else {
        panic!("one fetch answers one change");
    };
    assert_eq!(fetch.path, "INBOX");
    assert!(fetch.changed_since.is_some());
    assert!(!is_unread(&account, 1));
}
