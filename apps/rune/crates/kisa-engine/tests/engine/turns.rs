//! Background work and the user's changes both write an account's cached copies from what they last
//! read of the server. Neither may begin while the other is between reading and writing, or it
//! would put back what the other has just changed.

use kisa_demo::server::Command;
use kisa_engine::SyncSource;

use crate::support::mail::{Mail, gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];

async fn world() -> World {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    Mail::new("1").deliver_to_gmail(world.server(&me), INBOX);
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    world.server(&me).record_commands();

    world
}

fn is_fetch(command: &Command) -> bool {
    matches!(command, Command::Fetch { .. })
}

fn is_store(command: &Command) -> bool {
    matches!(command, Command::SetFlags { .. })
}

#[tokio::test(start_paused = true)]
async fn a_change_waits_for_the_mailbox_a_pass_is_reading() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    let mut pass = server.hold_commands(is_fetch);
    world.engine.request_sync(None, SyncSource::User);
    pass.reached_by(1).await;

    let reading = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1"));

        async move { engine.set_thread_read(&key, true).await }
    });
    settle().await;
    assert!(!server.commands().iter().any(is_store));

    pass.release();
    reading.await.expect("no panic").expect("it is read");
    assert!(!world.inbox(&me).await[0].is_unread);
}

#[tokio::test(start_paused = true)]
async fn a_pass_waits_for_the_change_the_user_is_making() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    let mut change = server.hold_commands(is_store);
    let reading = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1"));

        async move { engine.set_thread_read(&key, true).await }
    });
    change.reached_by(1).await;

    world.engine.request_sync(None, SyncSource::User);
    settle().await;
    assert_eq!(world.engine.sync_status(), std::slice::from_ref(&me));
    assert!(!server.commands().iter().any(is_fetch));

    change.release();
    reading.await.expect("no panic").expect("it is read");
    settle().await;
    assert!(server.commands().iter().any(is_fetch));
    assert!(!world.inbox(&me).await[0].is_unread);
}
