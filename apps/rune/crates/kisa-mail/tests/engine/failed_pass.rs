//! A pass that does not reach its end. What it saved before it failed stays saved, so the next
//! pass finds that mail cached and reports nothing: the failing pass is the only one that can hand
//! it over. And one folder the server will not open must not keep the rest of the account from
//! syncing.

use kisa_mail::session::UidSelection;
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::skeleton_step;
use tokio_util::sync::CancellationToken;

use crate::support::fake_server::{FakeImapServer, StatusFailure};
use crate::support::harness::{
    ALL_MAIL, Account, Recorder, TRASH, ending, generic_message, gmail_message, message_id,
    thread_id, with_flags, with_text,
};
use crate::support::memory_store::BodyState;

/// A Gmail account, synced, with one unread message that has just arrived.
async fn gmail_with_new_mail() -> Account {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("500", "500"));
    account.sync_fully().await;
    let arrived = with_flags(gmail_message("501", "501"), &[]);
    account.server.deliver(ALL_MAIL, arrived);

    account
}

/// Loses the connection when `lost` is asked about.
fn drop_at(server: &FakeImapServer, lost: &'static str) {
    server.fail_status(move |path| (path == lost).then_some(StatusFailure::Dropped));
}

/// Lists `refused` and will not open it.
fn refuse(server: &FakeImapServer, refused: &'static str) {
    server.fail_status(move |path| (path == refused).then_some(StatusFailure::Refused));
}

#[tokio::test]
async fn hands_over_what_earlier_mailboxes_saved_when_a_later_one_fails() {
    let mut account = gmail_with_new_mail().await;
    // All Mail is read first; the connection is lost on the way to Trash.
    drop_at(&account.server, TRASH);
    let failing = Recorder::default();

    let ended = account.pass_with(&failing).await;

    assert_eq!(ending(&ended), "connection");
    assert_eq!(
        failing.salvaged(),
        ThreadChanges {
            arrived: vec![message_id("501")],
            changed: vec![thread_id("501")],
            removed: Vec::new(),
        }
    );
}

#[tokio::test]
async fn hands_over_new_mail_saved_before_its_own_mailbox_failed() {
    let mut account = gmail_with_new_mail().await;
    // The new mail is fetched by UID and saved; the fetch of changed flags that follows, over a
    // range, is the one that loses the connection.
    account
        .server
        .drop_fetch(|_, selection| matches!(selection, UidSelection::Range { .. }));
    let failing = Recorder::default();

    let ended = account.pass_with(&failing).await;

    assert_eq!(ending(&ended), "connection");
    assert_eq!(failing.salvaged().arrived, [message_id("501")]);
}

#[tokio::test]
async fn reports_that_mail_once_so_the_pass_after_it_finds_nothing_new() {
    let mut account = gmail_with_new_mail().await;
    drop_at(&account.server, TRASH);
    let failing = Recorder::default();
    let _ = account.pass_with(&failing).await;
    account.server.clear_hooks();
    let retried = Recorder::default();

    let changes = account.pass_with(&retried).await.expect("the pass ends");

    assert_eq!(failing.salvaged().arrived, [message_id("501")]);
    assert!(changes.arrived.is_empty());
    assert_eq!(retried.salvaged(), ThreadChanges::default());
}

#[tokio::test]
async fn hands_nothing_over_when_the_pass_is_cancelled_as_on_disconnect() {
    let mut account = gmail_with_new_mail().await;
    let stop = CancellationToken::new();
    let stopping = stop.clone();
    // All Mail's new mail is saved by the time Trash is asked about.
    account.server.on_status(move |_, path| {
        if path == TRASH {
            stopping.cancel();
        }
    });
    let cancelled = Recorder::default();

    tokio::select! {
        biased;
        () = stop.cancelled() => {}
        _ = account.pass_with(&cancelled) => panic!("the pass is cancelled first"),
    }

    assert!(account.message("501").is_some());
    assert_eq!(cancelled.salvaged(), ThreadChanges::default());
}

// ---------------------------------------------------------------- A folder that will not open

#[tokio::test]
async fn a_refused_folder_is_left_out_and_the_rest_of_the_account_syncs() {
    let mut account = Account::icloud();
    let server = account.server.clone();
    server.deliver("INBOX", with_text(generic_message("inbox"), "hello"));
    server.deliver("Receipts", with_text(generic_message("receipt"), "paid"));
    // Junk is read after Receipts, so a pass that stopped there would miss it.
    server.deliver("Junk", with_text(generic_message("junk"), "offer"));
    refuse(&server, "Receipts");

    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    let body = |subject: &str| account.by_subject(subject).map(|message| message.body);
    assert_eq!(body("inbox"), Some(BodyState::Ready));
    assert_eq!(body("junk"), Some(BodyState::Ready));
    assert_eq!(body("receipt"), None);
    // Nothing is left for the steps to trip over on the next cycle.
    assert_eq!(skeleton_step(&mut account.scope()).await, Ok(None));
    assert_eq!(account.bodies().await, Ok(None));
}

#[tokio::test]
async fn a_refused_folder_is_read_again_once_the_server_opens_it() {
    let mut account = Account::icloud();
    account
        .server
        .deliver("Receipts", generic_message("receipt"));
    refuse(&account.server, "Receipts");
    account.sync_fully().await;
    account.server.clear_hooks();

    account.sync_fully().await;

    assert_eq!(account.paths_of(&account.ids("receipt").0), ["Receipts"]);
}

#[tokio::test]
async fn keeps_mail_that_may_only_have_moved_into_a_refused_folder() {
    let mut account = Account::icloud();
    let filed = with_text(generic_message("filed"), "kept");
    let uid = account.server.deliver("INBOX", filed);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");
    // Filed elsewhere into a folder that then will not open: the Inbox copy is gone, and the pass
    // cannot see where the message went.
    account.server.move_copy("INBOX", uid, "Receipts");
    refuse(&account.server, "Receipts");

    account.pass().await.expect("the pass ends");
    let while_refused = account.by_subject("filed").map(|message| message.body);
    account.server.clear_hooks();
    let changes = account.pass().await.expect("the pass ends");

    assert_eq!(while_refused, Some(BodyState::Ready));
    let message = account.by_subject("filed").expect("cached");
    assert_eq!(message.body, BodyState::Ready);
    assert_eq!(account.paths_of(&account.ids("filed").0), ["Receipts"]);
    // Known mail in a new place, not new mail.
    assert!(changes.arrived.is_empty());
}

#[tokio::test]
async fn a_refused_inbox_fails_the_pass_since_the_account_has_not_caught_up() {
    let mut account = Account::icloud();
    account.server.deliver("Junk", generic_message("junk"));
    refuse(&account.server, "INBOX");

    assert_eq!(ending(&account.pass().await), "mailbox missing");
}

#[tokio::test]
async fn a_refused_all_mail_fails_the_pass() {
    let mut account = Account::gmail();
    refuse(&account.server, ALL_MAIL);

    assert_eq!(ending(&account.pass().await), "mailbox missing");
}

#[tokio::test]
async fn a_connection_lost_at_a_folder_fails_the_pass() {
    let mut account = Account::icloud();
    drop_at(&account.server, "Receipts");

    assert_eq!(ending(&account.pass().await), "connection");
}

#[tokio::test]
async fn a_folder_rebuilt_after_it_was_opened_still_fails_the_pass() {
    let mut account = Account::icloud();
    let server = account.server.clone();
    server.deliver("Receipts", generic_message("receipt"));
    account.sync_fully().await;
    server.deliver("Receipts", generic_message("another"));
    // Rebuilt between the pass's STATUS and its first read: the UIDs the pass is about to ask for
    // belong to the mailbox as it was.
    server.on_next_read(|server| server.reset_uid_validity("Receipts"));

    assert_eq!(ending(&account.pass().await), "mailbox missing");
}
