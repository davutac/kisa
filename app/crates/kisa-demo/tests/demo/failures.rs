//! The ways a server can fail the engine, and that the engine's rules recover from each: what the
//! engine's own tests rely on these servers for.

use std::time::Duration;

use kisa_demo::server::{Command, Failure};
use kisa_mail::MailError;
use kisa_mail::ids::Uid;
use kisa_mail::mutations::{ThreadAction, apply_thread_action};
use kisa_mail::session::ImapSession;
use kisa_mail::store::DialectKind;

use crate::servers::{at, folder_server, message};
use crate::support::Account;

/// An account with this many messages in the Inbox, none cached.
fn account_with(count: u32) -> Account {
    let server = folder_server("a@kisa.example");

    for number in 1..=count {
        let subject = format!("mail {number}");
        server.deliver("INBOX", message(&subject), at(i64::from(number)));
    }

    Account::on(server, DialectKind::Generic)
}

fn cached_uids(account: &Account, path: &str) -> Vec<Uid> {
    account.store.uids_in(&account.id, path)
}

/// Another sync over a new connection brings the cache to what the server holds.
async fn assert_recovers(account: &mut Account) {
    account.server.clear_hooks();
    account.reconnect();
    account.sync_all().await.expect("the account syncs");

    for path in ["INBOX", "Archive", "Trash"] {
        let state = account.session.status(path).await.expect("it is there");
        let cached = cached_uids(account, path);
        assert_eq!(cached.len(), state.messages as usize, "{path}");
        assert!(cached.iter().all(|uid| account.server.holds(path, *uid)));
    }
}

#[tokio::test]
async fn a_connection_lost_between_pages_loses_and_repeats_no_mail() {
    let mut account = account_with(1200);
    let mut pages = 0;
    account.server.fail_commands(move |command| {
        pages += usize::from(matches!(command, Command::Fetch { .. }));
        (pages == 3).then_some(Failure::Dropped)
    });

    let failed = account.sync_all().await;
    assert!(matches!(failed, Err(MailError::Connection { .. })));
    assert!(!account.session.is_usable());
    let cached = cached_uids(&account, "INBOX").len();
    assert!((1..1200).contains(&cached), "{cached} were cached");

    assert_recovers(&mut account).await;
    assert_eq!(account.messages().len(), 1200);
}

/// The server moved the mail and Kisa never heard: the next pass has to find it once, in Trash.
#[tokio::test]
async fn a_lost_answer_leaves_the_change_made() {
    let mut account = account_with(1);
    account.sync_all().await.expect("the account syncs");
    let thread = account.conversation("mail 1").id;
    let moves = |command: &Command| matches!(command, Command::Move { .. });
    account.server.fail_next(moves, Failure::AnswerLost);

    let threads = std::slice::from_ref(&thread);
    let failed = apply_thread_action(&mut account.scope(), threads, ThreadAction::Trash).await;
    assert!(matches!(failed, Err(MailError::Connection { .. })));
    assert!(!account.server.holds("INBOX", 1) && account.server.holds("Trash", 1));

    assert_recovers(&mut account).await;
    assert!(account.conversation("mail 1").places().is_in_trash);
    assert_eq!(account.messages().len(), 1);
}

#[tokio::test]
async fn a_connection_lost_partway_through_a_command_leaves_part_of_it_done() {
    let mut account = account_with(3);
    let state = account.session.status("INBOX").await.expect("it is there");
    let moves = |command: &Command| matches!(command, Command::Move { .. });
    account.server.fail_next(moves, Failure::DroppedAfter(2));

    let failed = account
        .session
        .move_messages("INBOX", state.uid_validity, &[1, 2, 3], "Trash")
        .await;

    assert!(matches!(failed, Err(MailError::Connection { .. })));
    let held = |path| [1, 2, 3].map(|uid| account.server.holds(path, uid));
    assert_eq!(held("INBOX"), [false, false, true]);
    assert_eq!(held("Trash"), [true, true, false]);
}

/// UIDs read before a rebuild name other mail after it, so a command made with them does nothing.
#[tokio::test]
async fn a_rebuilt_mailbox_refuses_uids_of_the_one_before() {
    let mut account = account_with(3);
    account.sync_all().await.expect("the account syncs");
    account.server.expunge("INBOX", 1);
    let before = account.session.status("INBOX").await.expect("it is there");
    let expunges = |command: &Command| matches!(command, Command::Expunge { .. });
    let rebuild = |server: &kisa_demo::MemoryServer| server.reset_uid_validity("INBOX");
    account.server.on_next(expunges, rebuild);

    let refused = account
        .session
        .expunge("INBOX", before.uid_validity, &[2])
        .await;
    assert!(matches!(refused, Err(MailError::MailboxMissing { .. })));

    let after = account.session.status("INBOX").await.expect("it is there");
    assert_ne!(after.uid_validity, before.uid_validity);
    assert_eq!(after.messages, 2);

    assert_recovers(&mut account).await;
    assert_eq!(cached_uids(&account, "INBOX"), [1, 2]);
    assert_eq!(account.messages().len(), 2);
}

#[tokio::test]
async fn a_throttled_command_says_how_long_to_wait_and_keeps_the_connection() {
    let mut account = account_with(1);
    let retry_after = Some(Duration::from_secs(30));
    account
        .server
        .fail_next(Command::is_read, Failure::Throttled { retry_after });

    let throttled = account.sync_all().await;
    assert!(
        matches!(throttled, Err(MailError::Throttled { retry_after: told, .. }) if told == retry_after)
    );
    assert!(account.session.is_usable());
    account.sync_all().await.expect("the account syncs");
    assert_eq!(account.messages().len(), 1);
}

#[tokio::test]
async fn mail_that_arrives_during_a_pass_is_cached_once() {
    let mut account = account_with(2);
    account.server.on_next(Command::is_read, |server| {
        server.deliver("INBOX", message("late"), at(9));
    });

    account.sync_all().await.expect("the account syncs");
    account.sync_all().await.expect("the account syncs");

    assert_eq!(cached_uids(&account, "INBOX"), [1, 2, 3]);
    assert!(account.is_unread("late"));
}

#[tokio::test]
async fn a_command_abandoned_halfway_leaves_its_connection_unusable() {
    let account = account_with(1);
    let mut session = account.server.session();
    let mut hold = account.server.hold_commands(Command::is_read);
    let search = kisa_mail::session::MailboxSearch::All;

    tokio::select! {
        _ = session.has_message("INBOX", &search) => panic!("it is held"),
        () = hold.reached_by(1) => {}
    }
    hold.release();

    assert!(!session.is_usable());
    let refused = session.status("INBOX").await;
    assert!(matches!(refused, Err(MailError::Connection { .. })));

    // Another connection was never touched by it.
    let mut other = account.server.session();
    assert_eq!(other.has_message("INBOX", &search).await, Ok(true));
}

#[tokio::test]
async fn dropped_connections_end_waits_and_only_new_ones_work() {
    let account = account_with(1);
    let mut session = account.server.session();
    let began = account.server.next_watch();
    let options = kisa_mail::session::WatchOptions {
        max: Duration::from_secs(60),
        stop: tokio_util::sync::CancellationToken::new(),
    };

    let (ended, ()) = tokio::join!(session.watch("INBOX", options), async {
        began.await;
        account.server.drop_connections();
    });

    assert!(matches!(ended, Err(MailError::Connection { .. })));
    assert!(!session.is_usable());
    assert!(account.server.session().status("INBOX").await.is_ok());
}
