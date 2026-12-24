use std::time::Duration;

use kisa_contracts::KisaEvent;
use kisa_demo::MemoryServer;
use kisa_demo::server::Command;
use kisa_mail::ids::Uid;
use kisa_mail::session::{FetchFields, WatchOutcome};
use tokio::time::Instant;

use crate::support::mail::{ALL_MAIL, Mail, live_gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];

/// An idle engine that waits on its server.
async fn waiting_world() -> World {
    let me = account("me@example.com");
    let world = World::new([live_gmail(&me)]);
    Mail::new("1").deliver_to_gmail(world.server(&me), INBOX);
    world.engine.start().await;
    world.catch_up().await;
    settle().await;

    world
}

#[tokio::test(start_paused = true)]
async fn mail_is_listed_and_announced_the_moment_the_server_reports_it() {
    let world = waiting_world().await;
    let me = account("me@example.com");
    let began = Instant::now();

    Mail::new("2").deliver_to_gmail(world.server(&me), INBOX);
    settle().await;

    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(world.app.notifier.shown_ids(), ["2"]);
    assert_eq!(world.inbox(&me).await.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_change_made_elsewhere_is_shown_while_the_wait_goes_on() {
    let world = waiting_world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    let since = world.app.events.count();

    server.set_flags(ALL_MAIL, uid_of(server), &["\\Seen"]);
    settle().await;

    assert!(!world.inbox(&me).await[0].is_unread);
    let events = &world.app.events.all()[since..];
    assert!(
        events
            .iter()
            .any(|event| matches!(event, KisaEvent::ThreadListUpdated { .. }))
    );
    // No pass was needed for it.
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, KisaEvent::SyncStatusChanged { .. }))
    );
}

/// The wait holds the background's connection. A change must neither wait for it to run out nor
/// be undone by the refresh its own report starts.
#[tokio::test(start_paused = true)]
async fn the_users_change_goes_through_at_once_while_the_loop_waits() {
    let world = waiting_world().await;
    let me = account("me@example.com");
    let began = Instant::now();

    world
        .engine
        .trash_thread(&key(&me, "1"))
        .await
        .expect("it is trashed");
    assert_eq!(began.elapsed(), Duration::ZERO);
    settle().await;
    tokio::time::advance(Duration::from_secs(30)).await;
    settle().await;

    assert!(world.inbox(&me).await.is_empty());
}

/// A server whose waits all end with news would otherwise keep the account syncing for ever.
#[tokio::test(start_paused = true)]
async fn a_server_that_always_has_news_starts_a_pass_every_five_seconds() {
    let world = waiting_world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    server.record_commands();
    let reporting = server.clone();
    let task = tokio::spawn(async move {
        loop {
            reporting.next_watch().await;
            reporting.report("INBOX", WatchOutcome::Arrived);
        }
    });
    // Ends the wait that began before the reports did.
    server.report("INBOX", WatchOutcome::Arrived);
    let began = Instant::now();

    while began.elapsed() < Duration::from_secs(60) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    task.abort();

    let passes = server
        .commands()
        .iter()
        .filter(|command| matches!(command, Command::List))
        .count();
    assert!((6..=13).contains(&passes), "{passes} passes in a minute");
}

fn uid_of(server: &MemoryServer) -> Uid {
    server
        .snapshot(&FetchFields::default())
        .iter()
        .find(|held| held.mailbox.path == ALL_MAIL)
        .and_then(|held| held.messages.first())
        .expect("it holds the message")
        .uid
}
