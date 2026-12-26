use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kisa_contracts::{IndexStatus, KisaEvent};
use kisa_demo::server::{Command, Failure};
use kisa_engine::SyncSource;
use tokio::time::Instant;

use crate::support::mail::{ALL_MAIL, Mail, folders, gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];

fn status_of(event: &KisaEvent) -> Option<IndexStatus> {
    match event {
        KisaEvent::IndexProgressChanged(accounts) => accounts.first().map(|one| one.status),
        _ => None,
    }
}

/// The next pass finds such mail in the cache, and reports nothing of it.
#[tokio::test(start_paused = true)]
async fn mail_whose_text_fails_to_download_is_listed_at_once() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    server.fail_commands(|command| {
        matches!(command, Command::Fetch { fields, .. } if !fields.sections.is_empty())
            .then_some(Failure::Dropped)
    });

    let began = Instant::now();
    world.engine.start().await;
    settle().await;

    assert_eq!(world.listed_since(0).len(), 1);
    assert!(began.elapsed() < Duration::from_secs(1));
}

/// Signing in again must not wait for the next poll, and nothing else may try the password.
#[tokio::test(start_paused = true)]
async fn an_account_turned_away_waits_for_a_new_sign_in() {
    let me = account("me@example.com");
    let world = World::synced([gmail(&me)]).await;
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    server.drop_connections();
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&tries);
    server.fail_commands(move |command| {
        matches!(command, Command::SignIn { .. }).then(|| {
            counted.fetch_add(1, Ordering::SeqCst);
            Failure::SignInRefused
        })
    });
    let since = world.app.events.count();
    world.engine.request_sync(None, SyncSource::User);
    world
        .app
        .events
        .wait_for(since, |event| status_of(event) == Some(IndexStatus::Paused))
        .await;
    settle().await;
    let before = tries.load(Ordering::SeqCst);
    assert!(before > 0);

    world.engine.sync_on_focus();
    tokio::time::advance(Duration::from_secs(3600)).await;
    settle().await;
    assert_eq!(tries.load(Ordering::SeqCst), before, "it was tried again");

    server.clear_hooks();
    world.engine.account_connected(&me);
    world.catch_up().await;

    assert_eq!(world.inbox(&me).await.len(), 1);
    assert_eq!(
        world.engine.index_progress()[0].status,
        IndexStatus::Complete
    );
}

/// "Show in IMAP" turned off for All Mail: the server answers, and lists nothing to read. What is
/// cached must stay.
#[tokio::test(start_paused = true)]
async fn hidden_mail_is_reported_as_that_and_nothing_cached_is_lost() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;
    let since = world.app.events.count();
    server.hide(ALL_MAIL);
    world.engine.request_sync(None, SyncSource::User);

    world
        .app
        .events
        .wait_for(since, |event| status_of(event) == Some(IndexStatus::Hidden))
        .await;
    assert_eq!(world.inbox(&me).await.len(), 1);

    server.show(ALL_MAIL);
    world.catch_up().await;
    assert_eq!(world.inbox(&me).await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_cannot_be_polled_all_the_time_is_polled_every_two_minutes() {
    let me = account("me@example.com");
    let world = World::synced([folders(&me)]).await;
    let began = Instant::now();
    settle().await;
    Mail::new("new").deliver(world.server(&me), "INBOX");
    let since = world.app.events.count();

    world
        .app
        .events
        .wait_for(since, |event| {
            matches!(event, KisaEvent::ThreadListUpdated { .. })
        })
        .await;

    assert_eq!(began.elapsed().as_secs(), 120);
}

/// Tokio's clock stands still while a Mac sleeps, and a connection from before may be dead without
/// saying so.
#[tokio::test(start_paused = true)]
async fn waking_syncs_at_once_and_on_a_new_connection() {
    let me = account("me@example.com");
    let world = World::synced([folders(&me)]).await;
    settle().await;
    let server = world.server(&me);
    Mail::new("new").deliver(server, "INBOX");
    server.record_commands();
    let began = Instant::now();
    let since = world.app.events.count();

    world.slept_ms.fetch_add(8 * 3_600_000, Ordering::SeqCst);
    world.engine.computer_woke();
    world
        .app
        .events
        .wait_for(since, |event| {
            matches!(event, KisaEvent::ThreadListUpdated { .. })
        })
        .await;

    assert_eq!(began.elapsed(), Duration::ZERO);
    let signed_in = server
        .commands()
        .iter()
        .position(|command| matches!(command, Command::SignIn { .. }));
    let listed = server
        .commands()
        .iter()
        .position(|command| matches!(command, Command::List));
    assert!(signed_in.is_some() && signed_in < listed);
}

/// Work left running would write to a database that is closed, or open a connection nobody ends.
#[tokio::test(start_paused = true)]
async fn quitting_ends_work_under_way_and_leaves_no_connection() {
    let me = account("me@example.com");
    let mut world = World::new([gmail(&me)]);
    let server = world.server(&me).clone();
    Mail::new("1").deliver_to_gmail(&server, INBOX);
    world.engine.start().await;
    world.catch_up().await;
    server.record_commands();
    let mut held = server.hold_commands(|command| matches!(command, Command::SetFlags { .. }));
    let reading = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1"));

        async move { engine.set_thread_read(&key, true).await }
    });
    held.reached_by(1).await;

    world.engine.stop().await;

    assert!(reading.is_finished() || reading.await.expect("no panic").is_err());
    held.release();
    let commands = server.commands().len();
    world.engine.request_sync(None, SyncSource::User);
    world.engine.account_connected(&me);
    tokio::time::advance(Duration::from_secs(600)).await;
    settle().await;
    assert_eq!(server.commands().len(), commands);
    assert!(
        server
            .commands()
            .iter()
            .any(|command| matches!(command, Command::SignOut))
    );

    // What it did not finish is finished by the next start.
    world.restart().await;
    world.catch_up().await;
    let is_seen = server.snapshot(&kisa_mail::session::FetchFields {
        flags: true,
        ..Default::default()
    });
    let is_seen = is_seen
        .iter()
        .flat_map(|held| &held.messages)
        .any(|message| message.flags.contains(&"\\Seen".to_owned()));
    assert_eq!(world.inbox(&me).await[0].is_unread, !is_seen);
}
