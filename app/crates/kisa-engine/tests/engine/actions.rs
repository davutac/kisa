use std::time::Duration;

use kisa_demo::server::{Command, Failure};
use tokio::time::Instant;

use crate::support::mail::{Mail, gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];

#[tokio::test(start_paused = true)]
async fn announces_new_mail_that_the_actions_refresh_found_first() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1000").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;
    Mail::new("1001").deliver_to_gmail(server, INBOX);

    world
        .engine
        .trash_thread(&key(&me, "1000"))
        .await
        .expect("it is trashed");
    settle().await;

    assert_eq!(world.app.notifier.shown_ids(), ["1001"]);
}

/// The UI drops its own guess at a conversation when the action answers. If the event left the
/// conversation out, its row would jump back.
#[tokio::test(start_paused = true)]
async fn keeps_the_conversation_it_acted_on_in_a_crowded_list_event() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1000").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;

    // More new conversations than one event carries, all newer than it.
    for id in 1001..=1200 {
        Mail {
            later: 1,
            ..Mail::new(&id.to_string())
        }
        .deliver_to_gmail(server, INBOX);
    }
    let since = world.app.events.count();

    world
        .engine
        .trash_thread(&key(&me, "1000"))
        .await
        .expect("it is trashed");

    let listed = world.listed_since(since);
    assert_eq!(listed.len(), 200);
    assert_eq!(listed[0].thread_id, "1000");
    assert_eq!(listed[0].places, ["trash"]);
}

/// What it saved is cached, so the pass that follows reports nothing: only the failing action can
/// show and announce it.
#[tokio::test(start_paused = true)]
async fn shows_and_announces_mail_it_had_saved_when_it_failed() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1000").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;
    Mail::new("1001").deliver_to_gmail(server, INBOX);
    // The refresh fetches the new mail and saves it, then reads flags again, which loses the
    // connection.
    let mut reads = 0;
    server.fail_commands(move |command| {
        let is_read = matches!(command, Command::Fetch { .. });
        reads += usize::from(is_read);

        (is_read && reads == 2).then_some(Failure::Dropped)
    });
    let since = world.app.events.count();

    let trashing = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1000"));

        async move { engine.trash_thread(&key).await }
    });
    settle().await;

    assert!(!trashing.is_finished());
    assert!(
        world
            .listed_since(since)
            .iter()
            .any(|thread| thread.thread_id == "1001")
    );
    assert_eq!(world.app.notifier.shown_ids(), ["1001"]);
    // The conversation did move, which the next try finds out.
    let trashed = trashing.await.expect("no panic");
    assert_eq!(trashed, Ok(()));
    world.catch_up().await;
    assert_eq!(world.app.notifier.shown_ids(), ["1001"]);
    let inbox = world.inbox(&me).await;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].thread_id, "1001");
}

/// Whether the server did it is not known, so the cache must not wait two minutes to find out.
#[tokio::test(start_paused = true)]
async fn an_action_whose_answer_was_lost_is_caught_up_with_at_once() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1000").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    server.fail_next(Command::is_change, Failure::AnswerLost);
    let began = Instant::now();

    let trashing = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1000"));

        async move { engine.trash_thread(&key).await }
    });
    settle().await;

    assert!(world.inbox(&me).await.is_empty());
    assert!(began.elapsed() < Duration::from_secs(1));
    let trashed = trashing.await.expect("no panic");
    assert_eq!(trashed, Ok(()));
}

/// The window that asked may be gone before the server has answered.
#[tokio::test(start_paused = true)]
async fn an_action_nobody_waits_for_any_more_is_carried_out_and_shown() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1000").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;
    let since = world.app.events.count();
    let mut read_back = server.hold_commands(Command::is_read);
    let trashing = tokio::spawn({
        let (engine, key) = (world.engine.clone(), key(&me, "1000"));

        async move { engine.trash_thread(&key).await }
    });
    read_back.reached_by(1).await;

    trashing.abort();
    settle().await;
    read_back.release();
    settle().await;

    assert_eq!(world.listed_since(since)[0].places, ["trash"]);
    assert!(world.inbox(&me).await.is_empty());
}
