use std::time::Duration;

use kisa_contracts::KisaEvent;
use kisa_demo::server::{Command, Failure};
use kisa_engine::{EngineError, SyncSource};

use crate::support::mail::{Mail, gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];

const LEFT: &str = "SELECT count(*) FROM (
    SELECT account_id FROM mail_messages UNION ALL SELECT account_id FROM mail_threads
    UNION ALL SELECT account_id FROM mail_message_locations
    UNION ALL SELECT account_id FROM mail_mailboxes UNION ALL SELECT account_id FROM mail_labels
  ) WHERE account_id = 'me@example.com'";

/// Two accounts that hold the same ids for different mail.
async fn world() -> World {
    let (me, other) = (account("me@example.com"), account("other@example.com"));
    let world = World::new([gmail(&me), gmail(&other)]);

    for (id, subject) in [(&me, "Mine"), (&other, "Theirs")] {
        Mail {
            subject,
            ..Mail::new("1")
        }
        .deliver_to_gmail(world.server(id), INBOX);
    }
    world.engine.start().await;
    world.catch_up().await;

    world
}

/// Work that came to its end after the deletion would write the account's mail back.
#[tokio::test(start_paused = true)]
async fn all_work_has_ended_before_anything_is_deleted_and_none_starts_until_after() {
    let world = world().await;
    let (me, other) = (account("me@example.com"), account("other@example.com"));
    let server = world.server(&me);
    Mail::new("2").deliver_to_gmail(server, INBOX);
    let mut held = server.hold_commands(|command| matches!(command, Command::Fetch { .. }));
    world.engine.request_sync(Some(&me), SyncSource::User);
    let reading = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1"));

        async move { engine.set_thread_read(&key, true).await }
    });
    // The loop's pass waits for the server, and the user's change for its turn after it.
    held.reached_by(1).await;
    settle().await;

    let suspended = world.engine.suspend_account(&me).await;
    assert_eq!(
        reading.await.expect("no panic"),
        Err(EngineError::Disconnecting)
    );
    held.release();
    world.delete_account_row(&me);
    suspended.forget_mail().await.expect("it is forgotten");
    let refused = world.engine.trash_thread(&key(&me, "1")).await;
    assert_eq!(refused, Err(EngineError::Disconnecting));
    drop(suspended);

    world.engine.request_sync(None, SyncSource::User);
    tokio::time::advance(Duration::from_secs(600)).await;
    settle().await;
    assert_eq!(world.column::<i64>(LEFT), [0]);
    assert_eq!(
        world.engine.trash_thread(&key(&me, "1")).await,
        Err(EngineError::NotConnected)
    );

    // The other account goes on, with its own mail under the same ids.
    world.catch_up().await;
    let inbox = world.inbox(&other).await;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].subject, "Theirs");
}

/// The UI replaces its whole list with each event, so the account has to leave the list, and the
/// others have to stay on it.
#[tokio::test(start_paused = true)]
async fn progress_and_the_badge_lose_the_account() {
    let world = world().await;
    let me = account("me@example.com");
    let since = world.app.events.count();
    assert_eq!(world.app.shell.badge(), 2);

    let suspended = world.engine.suspend_account(&me).await;
    world.delete_account_row(&me);
    suspended.forget_mail().await.expect("it is forgotten");

    let progress = world
        .app
        .events
        .wait_for(since, |event| {
            matches!(event, KisaEvent::IndexProgressChanged(_))
        })
        .await;
    let KisaEvent::IndexProgressChanged(accounts) = progress else {
        unreachable!("it was picked for that")
    };
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].account_id, "other@example.com");
    assert_eq!(world.app.shell.badge(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_account_whose_disconnect_failed_goes_on_syncing() {
    let world = world().await;
    let me = account("me@example.com");

    drop(world.engine.suspend_account(&me).await);
    Mail::new("2").deliver_to_gmail(world.server(&me), INBOX);
    world.catch_up().await;

    assert_eq!(world.inbox(&me).await.len(), 2);
}

/// Disconnecting must not wait on a server that is gone.
#[tokio::test(start_paused = true)]
async fn an_account_connected_again_starts_from_nothing() {
    let me = account("me@example.com");
    let world = world().await;
    world.server(&me).fail_commands(|_| Some(Failure::Dropped));
    let suspended = world.engine.suspend_account(&me).await;
    suspended.forget_mail().await.expect("it is forgotten");
    drop(suspended);
    assert_eq!(world.column::<i64>(LEFT), [0]);

    world.server(&me).clear_hooks();
    world.engine.account_connected(&me);
    world.catch_up().await;

    assert_eq!(world.inbox(&me).await[0].subject, "Mine");
    // What it had is no news.
    assert!(world.app.notifier.shown().is_empty());
}
