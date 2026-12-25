//! What the user did is saved before the server is asked, and gets there whatever happens between.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kisa_contracts::{BulkOperation, BulkRequest, KisaEvent, ThreadLoadRequest};
use kisa_demo::MemoryServer;
use kisa_demo::server::{Command, Delivery, Failure};
use kisa_engine::EngineError;
use kisa_mail::ids::{LabelId, SystemLabel, user_label_id};
use kisa_mail::session::FetchFields;
use tokio::task::JoinHandle;

use crate::support::mail::{Mail, TRASH, folders, gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];
const CHANGES: &str = "SELECT count(*) FROM mail_changes WHERE done_at IS NULL";

fn go_offline(server: &MemoryServer) {
    server.drop_connections();
    server.fail_commands(|_| Some(Failure::Dropped));
}

/// One account with two conversations, whose server records from here on.
async fn world() -> World {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);

    for id in ["1", "2"] {
        Mail::new(id).deliver_to_gmail(world.server(&me), INBOX);
    }

    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    world.server(&me).record_commands();

    world
}

fn trash(world: &World, id: &str) -> JoinHandle<Result<(), EngineError>> {
    let (engine, key) = (world.engine.clone(), key(&account("me@example.com"), id));

    tokio::spawn(async move { engine.trash_thread(&key).await })
}

fn restore(world: &World, id: &str) -> JoinHandle<bool> {
    let engine = world.engine.clone();
    let request = BulkRequest {
        is_undo: true,
        operation: BulkOperation::MoveToInbox,
        threads: vec![key(&account("me@example.com"), id)],
    };

    tokio::spawn(async move {
        engine
            .bulk_mutate_threads(request)
            .await
            .expect("a valid selection")
            .failed
            .is_empty()
    })
}

fn held_in(server: &MemoryServer, path: &str) -> usize {
    server
        .snapshot(&FetchFields::default())
        .iter()
        .filter(|held| held.mailbox.path == path)
        .map(|held| held.messages.len())
        .sum()
}

fn asked_to_change(server: &MemoryServer) -> usize {
    server
        .commands()
        .iter()
        .filter(|command| command.is_change())
        .count()
}

/// The operations the lists were last told to show as done.
fn shown_as_done(world: &World) -> Vec<BulkOperation> {
    world
        .app
        .events
        .all()
        .into_iter()
        .rev()
        .find_map(|event| match event {
            KisaEvent::MailChangesWaiting { changes, .. } => Some(changes),
            _ => None,
        })
        .unwrap_or_default()
        .into_iter()
        .map(|change| change.operation)
        .collect()
}

fn failures(world: &World) -> usize {
    world
        .app
        .events
        .all()
        .iter()
        .filter(|event| matches!(event, KisaEvent::MailChangeFailed { .. }))
        .count()
}

#[tokio::test(start_paused = true)]
async fn a_change_made_offline_is_shown_and_made_after_a_restart() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    go_offline(&server);
    let trashing = trash(&world, "1");
    settle().await;
    // Whoever asked shows it.
    assert!(shown_as_done(&world).is_empty());

    world.restart().await;
    settle().await;
    assert!(trashing.await.expect("no panic").is_err());
    assert_eq!(held_in(&server, TRASH), 0);
    assert_eq!(shown_as_done(&world), [BulkOperation::Trash]);

    server.clear_hooks();
    world.engine.came_online();
    settle().await;
    assert_eq!(held_in(&server, TRASH), 1);
    assert!(shown_as_done(&world).is_empty());
    assert_eq!(world.column::<i64>(CHANGES), [0]);
    assert_eq!(world.inbox(&me).await.len(), 1);
    assert_eq!(failures(&world), 0);
}

#[tokio::test(start_paused = true)]
async fn a_change_cut_short_by_quitting_is_made_at_the_next_start() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    let mut held = server.hold_commands(Command::is_change);
    let _trashing = trash(&world, "1");
    held.reached_by(1).await;
    let _next = trash(&world, "2");
    settle().await;

    world.reopen().await;
    held.release();
    server.clear_hooks();
    world.engine.start().await;
    settle().await;

    assert_eq!(held_in(&server, TRASH), 2);
    assert!(world.inbox(&me).await.is_empty());
}

/// The server filed the copy, and Kisa was closed before it heard so.
#[tokio::test(start_paused = true)]
async fn a_label_whose_answer_was_lost_is_not_filed_twice() {
    let me = account("me@example.com");
    let mut world = World::new([folders(&me)]);
    let server = world.server(&me).clone();
    server.deliver("INBOX", Mail::new("1").message(), Delivery::default());
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    let thread = world.inbox(&me).await.remove(0);
    server.fail_next(Command::is_change, Failure::AnswerLost);
    let _labelling = tokio::spawn({
        let engine = world.engine.clone();
        let key = key(&me, thread.thread_id.as_str());

        async move {
            engine
                .set_thread_label(&key, user_label_id("Receipts"), true)
                .await
        }
    });
    while held_in(&server, "Receipts") == 0 {
        tokio::task::yield_now().await;
    }

    world.restart().await;
    world.catch_up().await;

    assert_eq!(held_in(&server, "Receipts"), 1);
    assert_eq!(world.column::<i64>(CHANGES), [0]);
}

#[tokio::test(start_paused = true)]
async fn undoing_what_the_server_was_not_asked_for_asks_it_for_nothing() {
    let world = world().await;
    let server = world.server(&account("me@example.com"));
    go_offline(server);
    let trashing = trash(&world, "1");
    settle().await;

    assert!(restore(&world, "1").await.expect("no panic"));
    assert_eq!(trashing.await.expect("no panic"), Ok(()));
    server.clear_hooks();
    world.engine.came_online();
    settle().await;

    assert_eq!(asked_to_change(server), 0);
    assert_eq!(world.inbox(&account("me@example.com")).await.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn undoing_a_change_under_way_follows_it() {
    let world = world().await;
    let server = world.server(&account("me@example.com"));
    let mut held = server.hold_commands(Command::is_change);
    let trashing = trash(&world, "1");
    held.reached_by(1).await;
    let restoring = restore(&world, "1");
    settle().await;
    held.release();

    assert_eq!(trashing.await.expect("no panic"), Ok(()));
    assert!(restoring.await.expect("no panic"));
    assert_eq!(held_in(server, TRASH), 0);
    assert_eq!(asked_to_change(server), 2);
    assert_eq!(world.inbox(&account("me@example.com")).await.len(), 2);
}

/// An inverse of something that did not happen would move mail the user never moved.
#[tokio::test(start_paused = true)]
async fn undoing_what_the_server_refuses_asks_it_for_nothing() {
    let world = world().await;
    let server = world.server(&account("me@example.com"));
    let mut held = server.hold_commands(Command::is_change);
    server.fail_next(Command::is_change, Failure::Refused);
    let trashing = trash(&world, "1");
    held.reached_by(1).await;
    let restoring = restore(&world, "1");
    settle().await;
    held.release();

    assert!(trashing.await.expect("no panic").is_err());
    assert!(restoring.await.expect("no panic"));
    settle().await;
    // A refused command is not among those carried out.
    assert_eq!(asked_to_change(server), 0);
    assert_eq!(world.column::<i64>(CHANGES), [0]);
}

#[tokio::test(start_paused = true)]
async fn a_refused_change_holds_up_no_other_and_is_reported_when_nobody_waits() {
    let mut world = world().await;
    let server = world.server(&account("me@example.com")).clone();
    go_offline(&server);
    let _first = trash(&world, "1");
    let _second = trash(&world, "2");
    settle().await;
    world.reopen().await;
    server.clear_hooks();
    server.fail_next(Command::is_change, Failure::Refused);

    world.engine.start().await;
    settle().await;

    assert_eq!(failures(&world), 1);
    assert_eq!(held_in(&server, TRASH), 1);
    assert!(shown_as_done(&world).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_conversation_read_offline_is_marked_read_once_later() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    go_offline(server);

    for _ in 0..2 {
        world
            .engine
            .load_thread(ThreadLoadRequest {
                cached_only: false,
                key: key(&me, "1"),
            })
            .await
            .expect("it is cached");
    }
    assert_eq!(world.column::<i64>(CHANGES), [1]);
    server.clear_hooks();
    world.engine.came_online();
    settle().await;

    assert_eq!(asked_to_change(server), 1);
    assert_eq!(world.app.shell.badge(), 1);
}

#[tokio::test(start_paused = true)]
async fn quitting_waits_for_what_is_under_way_and_not_for_a_server_out_of_reach() {
    let me = account("me@example.com");
    let world = world().await;
    let server = world.server(&me);
    let _trashing = trash(&world, "1");
    // Asked for, as the user can close the window at once.
    while world.column::<i64>(CHANGES) == [0] {
        tokio::task::yield_now().await;
    }
    world.engine.finish_changes().await;
    assert_eq!(held_in(server, TRASH), 1);

    go_offline(server);
    let _next = trash(&world, "2");
    settle().await;
    let began = tokio::time::Instant::now();
    world.engine.finish_changes().await;
    assert_eq!(began.elapsed(), std::time::Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_disconnected_accounts_changes_go_with_it() {
    let (me, other) = (account("me@example.com"), account("other@example.com"));
    let world = World::new([gmail(&me), gmail(&other)]);

    for id in [&me, &other] {
        Mail::new("1").deliver_to_gmail(world.server(id), INBOX);
    }

    world.engine.start().await;
    world.catch_up().await;
    settle().await;

    for id in [&me, &other] {
        go_offline(world.server(id));
        let (engine, key) = (world.engine.clone(), key(id, "1"));
        tokio::spawn(async move { engine.trash_thread(&key).await });
    }

    settle().await;
    let suspended = world.engine.suspend_account(&me).await;
    world.delete_account_row(&me);
    suspended.forget_mail().await.expect("it is forgotten");
    drop(suspended);

    assert_eq!(
        world.column::<String>("SELECT account_id FROM mail_changes WHERE done_at IS NULL"),
        [other.as_str()]
    );
    world.server(&other).clear_hooks();
    world.engine.came_online();
    settle().await;
    assert_eq!(held_in(world.server(&other), TRASH), 1);
    assert_eq!(held_in(world.server(&me), TRASH), 0);
}

/// The window can close in the moment the user acts.
#[tokio::test(start_paused = true)]
async fn quitting_at_once_saves_what_was_asked_for_first() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    go_offline(&server);
    let trashing = world.engine.trash_thread(&key(&me, "1"));
    let finishing = world.engine.finish_changes();
    let _trashing = tokio::spawn(trashing);

    finishing.await;
    assert_eq!(world.column::<i64>(CHANGES), [1]);
    world.reopen().await;
    server.clear_hooks();
    world.engine.start().await;
    settle().await;

    assert_eq!(held_in(&server, TRASH), 1);
}

/// Requests run side by side, and only what each does first says which came first.
#[tokio::test(start_paused = true)]
async fn actions_are_made_in_the_order_they_were_called() {
    let world = world().await;
    let me = account("me@example.com");
    let threads = vec![key(&me, "1"), key(&me, "2")];
    let reporting = world.engine.bulk_mutate_threads(BulkRequest {
        is_undo: false,
        operation: BulkOperation::MoveToSpam,
        threads: threads.clone(),
    });
    let undoing = world.engine.bulk_mutate_threads(BulkRequest {
        is_undo: true,
        operation: BulkOperation::MoveToInbox,
        threads,
    });

    let (undone, reported) = tokio::join!(undoing, reporting);

    assert!(reported.expect("a valid selection").failed.is_empty());
    assert!(undone.expect("a valid selection").failed.is_empty());
    assert_eq!(world.inbox(&me).await.len(), 2);
}

/// Being offline for days is no reason to drop anything.
#[tokio::test(start_paused = true)]
async fn not_reaching_the_server_is_no_attempt() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    go_offline(&server);
    let _trashing = trash(&world, "1");
    settle().await;
    world.reopen().await;
    world.execute("UPDATE mail_changes SET attempts = 19");
    world.engine.start().await;
    tokio::time::sleep(std::time::Duration::from_secs(24 * 60 * 60)).await;
    assert_eq!(world.column::<i64>(CHANGES), [1]);

    server.clear_hooks();
    world.engine.came_online();
    settle().await;
    assert_eq!(held_in(&server, TRASH), 1);
}

#[tokio::test(start_paused = true)]
async fn undo_leaves_mail_alone_that_was_not_acted_on() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    let thread = key(&me, "1");
    let label = user_label_id("Receipts");
    world
        .engine
        .set_thread_label(&thread, label.clone(), true)
        .await
        .expect("it is labelled");
    Mail {
        thread: Some("1"),
        later: 1000,
        ..Mail::new("3")
    }
    .deliver_to_gmail(server, &["\\Inbox", "Receipts"]);
    world.catch_up().await;

    let undone = world
        .engine
        .bulk_mutate_threads(BulkRequest {
            is_undo: true,
            operation: BulkOperation::SetLabel {
                applied: false,
                label_id: label,
            },
            threads: vec![thread],
        })
        .await
        .expect("a valid selection");

    assert!(undone.failed.is_empty());
    assert_eq!(
        world.column::<String>(
            "SELECT DISTINCT message_id FROM mail_message_locations
             WHERE label_ids LIKE '%Receipts%'"
        ),
        ["3"]
    );
}

/// Otherwise the part that was done would stay, though the user took it back.
#[tokio::test(start_paused = true)]
async fn undoing_what_was_refused_partway_takes_back_the_part_that_was_done() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    Mail {
        thread: Some("1"),
        later: 1000,
        ..Mail::new("3")
    }
    .deliver_to_gmail(server, INBOX);
    world.catch_up().await;
    let mut held = server.hold_commands(Command::is_change);
    server.fail_next(Command::is_change, Failure::DroppedAfter(1));
    let trashing = trash(&world, "1");
    held.reached_by(1).await;
    let restoring = restore(&world, "1");
    settle().await;
    server.fail_next(Command::is_change, Failure::Refused);
    held.release();

    assert!(trashing.await.expect("no panic").is_err());
    assert!(restoring.await.expect("no panic"));
    settle().await;
    assert_eq!(held_in(server, TRASH), 0);
    assert_eq!(world.column::<i64>(CHANGES), [0]);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_cannot_be_read_holds_up_no_other() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    go_offline(&server);
    let _first = trash(&world, "1");
    settle().await;
    let _second = trash(&world, "2");
    settle().await;
    world.reopen().await;
    world.execute(
        "UPDATE mail_changes SET message_ids = 'invalid'
         WHERE id = (SELECT min(id) FROM mail_changes)",
    );
    server.clear_hooks();

    world.engine.start().await;
    settle().await;

    assert_eq!(held_in(&server, TRASH), 1);
}

/// Kisa marks mail read by itself, and never unread.
#[tokio::test(start_paused = true)]
async fn a_read_state_the_user_asked_for_is_reported_when_it_fails() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    let thread = key(&me, "1");
    world
        .engine
        .set_thread_read(&thread, true)
        .await
        .expect("it is marked");
    go_offline(&server);
    let _marking = tokio::spawn(world.engine.set_thread_read(&thread, false));
    settle().await;
    world.reopen().await;
    server.clear_hooks();
    server.fail_next(Command::is_change, Failure::Refused);

    world.engine.start().await;
    settle().await;

    assert_eq!(world.column::<i64>(CHANGES), [0]);
    assert_eq!(failures(&world), 1);
}

/// The mailbox was numbered afresh while Kisa was closed. An empty search for the old copies must not
/// pass as done.
#[tokio::test(start_paused = true)]
async fn a_change_waits_for_a_rebuilt_mailbox_to_be_read() {
    let me = account("me@example.com");
    let mut world = World::new([folders(&me)]);
    let server = world.server(&me).clone();
    server.deliver("INBOX", Mail::new("1").message(), Delivery::default());
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    let thread = world.inbox(&me).await.remove(0);
    go_offline(&server);
    let _trashing = trash(&world, thread.thread_id.as_str());
    settle().await;
    world.reopen().await;
    server.reset_uid_validity("INBOX");
    server.clear_hooks();

    world.engine.start().await;
    world.catch_up().await;
    settle().await;

    assert_eq!(world.column::<i64>(CHANGES), [0]);
    assert_eq!(held_in(&server, "INBOX"), 0);
    assert!(world.inbox(&me).await.is_empty());
}

fn undo_label(label_id: &LabelId, applied: bool) -> BulkRequest {
    BulkRequest {
        is_undo: true,
        operation: BulkOperation::SetLabel {
            applied,
            label_id: label_id.clone(),
        },
        threads: vec![key(&account("me@example.com"), "1")],
    }
}

/// Which messages have the label, on the server's word.
async fn filed_in_receipts(world: &World) -> Vec<String> {
    world.catch_up().await;

    world.column(
        "SELECT DISTINCT message_id FROM mail_message_locations
         WHERE label_ids LIKE '%Receipts%' ORDER BY message_id",
    )
}

/// The conversation's second message, which has the label.
fn deliver_receipt(world: &World) {
    Mail {
        thread: Some("1"),
        later: 1000,
        ..Mail::new("3")
    }
    .deliver_to_gmail(
        world.server(&account("me@example.com")),
        &["\\Inbox", "Receipts"],
    );
}

#[tokio::test(start_paused = true)]
async fn undoing_a_label_after_a_star_leaves_later_mail_its_label() {
    let world = world().await;
    let thread = key(&account("me@example.com"), "1");
    let label = user_label_id("Receipts");

    for label in [label.clone(), SystemLabel::Starred.into()] {
        world
            .engine
            .set_thread_label(&thread, label, true)
            .await
            .expect("the server labels it");
    }

    deliver_receipt(&world);
    world.catch_up().await;
    world
        .engine
        .bulk_mutate_threads(undo_label(&label, false))
        .await
        .expect("a valid selection");

    assert_eq!(filed_in_receipts(&world).await, ["3"]);
}

#[tokio::test(start_paused = true)]
async fn undoing_a_label_gives_it_back_only_to_the_messages_that_had_it() {
    let world = world().await;
    let thread = key(&account("me@example.com"), "1");
    let label = user_label_id("Receipts");
    deliver_receipt(&world);
    world.catch_up().await;

    world
        .engine
        .set_thread_label(&thread, label.clone(), false)
        .await
        .expect("the server takes it off");
    assert!(filed_in_receipts(&world).await.is_empty());
    world
        .engine
        .bulk_mutate_threads(undo_label(&label, true))
        .await
        .expect("a valid selection");

    assert_eq!(filed_in_receipts(&world).await, ["3"]);
}

/// Each folder is asked for apart, and the second refuses.
#[tokio::test(start_paused = true)]
async fn undo_takes_back_the_folder_that_was_done_before_another_was_refused() {
    let me = account("me@example.com");
    let world = World::new([folders(&me)]);
    let server = world.server(&me);

    for path in ["INBOX", "Receipts"] {
        Mail::new("1").deliver(server, path);
    }

    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    let thread = world.inbox(&me).await.remove(0);
    let mut held = server.hold_commands(Command::is_change);
    let mut asked = 0;
    server.fail_commands(move |command| {
        asked += usize::from(command.is_change());

        (command.is_change() && asked == 2).then_some(Failure::Refused)
    });

    let trashing = trash(&world, thread.thread_id.as_str());
    held.reached_by(1).await;
    let restoring = restore(&world, thread.thread_id.as_str());
    settle().await;
    held.release();

    assert!(trashing.await.expect("no panic").is_err());
    assert!(restoring.await.expect("no panic"));
    let held = ["INBOX", "Receipts", "Deleted Messages"].map(|path| held_in(server, path));
    assert_eq!(held, [1, 1, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_damaged_change_holds_up_no_other() {
    let mut world = world().await;
    let server = world.server(&account("me@example.com")).clone();
    go_offline(&server);

    for id in ["1", "2"] {
        drop(trash(&world, id));
        settle().await;
    }

    world.reopen().await;
    world.execute(
        "UPDATE mail_changes SET attempts = -1 WHERE id = (SELECT min(id) FROM mail_changes)",
    );
    server.clear_hooks();
    world.engine.start().await;
    settle().await;

    assert_eq!(held_in(&server, TRASH), 1);
}

#[tokio::test(start_paused = true)]
async fn undo_of_trash_leaves_mail_that_was_in_trash_before() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    server.deliver(
        TRASH,
        Mail::new("3").message(),
        Delivery {
            gmail_thread_id: Some("1".into()),
            gmail_message_id: Some("3".into()),
            ..Delivery::default()
        },
    );
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    assert_eq!(held_in(server, TRASH), 1);
    trash(&world, "1")
        .await
        .expect("no panic")
        .expect("it is done");
    assert_eq!(held_in(server, TRASH), 2);
    assert!(restore(&world, "1").await.expect("it is done"));
    assert_eq!(held_in(server, TRASH), 1);
}

/// Nothing of it was done, so there is nothing to reverse. The rest of the conversation is not its business.
#[tokio::test(start_paused = true)]
async fn undo_of_a_refused_change_does_nothing() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    deliver_receipt(&world);
    world.catch_up().await;
    let label = user_label_id("Receipts");
    server.fail_next(Command::is_change, Failure::Refused);
    assert!(
        world
            .engine
            .set_thread_label(&key(&me, "1"), label.clone(), true)
            .await
            .is_err()
    );
    let undone = world
        .engine
        .bulk_mutate_threads(undo_label(&label, false))
        .await
        .expect("it is done");
    assert!(undone.failed.is_empty());
    assert_eq!(filed_in_receipts(&world).await, ["3"]);
}

#[tokio::test(start_paused = true)]
async fn undo_of_archive_leaves_the_copy_that_was_archived_before() {
    let me = account("me@example.com");
    let world = World::new([folders(&me)]);
    let server = world.server(&me);
    for path in ["INBOX", "Archive"] {
        Mail::new("1").deliver(server, path);
    }
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    let thread = world.inbox(&me).await.remove(0).key();
    world
        .engine
        .set_thread_label(&thread, SystemLabel::Inbox.into(), false)
        .await
        .expect("it is done");
    assert_eq!(held_in(server, "Archive"), 2);
    let undone = world
        .engine
        .bulk_mutate_threads(BulkRequest {
            is_undo: true,
            operation: BulkOperation::SetLabel {
                applied: true,
                label_id: SystemLabel::Inbox.into(),
            },
            threads: vec![thread],
        })
        .await
        .expect("it is done");
    assert!(undone.failed.is_empty());
    assert_eq!(
        (held_in(server, "INBOX"), held_in(server, "Archive")),
        (1, 1)
    );
}

/// The cache can know that a message left before it knows where to.
#[tokio::test(start_paused = true)]
async fn mail_moved_elsewhere_is_waited_for_until_a_sync_finds_it() {
    let me = account("me@example.com");
    let world = World::new([folders(&me)]);
    let server = world.server(&me);
    let uid = Mail::new("1").deliver(server, "INBOX");
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    let thread = world.inbox(&me).await.remove(0).key();
    let turn = world.engine.cache_turn(&me).await;
    let changing = trash(&world, thread.thread_id.as_str());
    settle().await;
    assert_eq!(world.column::<i64>(CHANGES), [1]);
    server.move_message("INBOX", uid, "Receipts");
    world.execute("DELETE FROM mail_message_locations WHERE mailbox_path='INBOX'");
    drop(turn);
    changing.await.expect("no panic").expect("it is done");
    world.catch_up().await;
    assert_eq!(held_in(server, "Deleted Messages"), 1);
}

#[tokio::test(start_paused = true)]
async fn undo_reaches_only_the_accounts_that_changed() {
    let me = account("me@example.com");
    let other = account("other@example.com");
    let world = World::new([gmail(&me), gmail(&other)]);
    let a = world.server(&me);
    let b = world.server(&other);
    Mail::new("1").deliver_to_gmail(a, INBOX);
    Mail::new("1").deliver_to_gmail(b, INBOX);
    Mail {
        thread: Some("1"),
        later: 1000,
        ..Mail::new("3")
    }
    .deliver_to_gmail(a, &["Receipts"]);
    world.engine.start().await;
    world.catch_up().await;
    settle().await;
    let labels = || {
        world.column::<String>("SELECT label_ids FROM mail_message_locations WHERE message_id='3'")
    };
    let before = labels();
    a.fail_next(Command::is_change, Failure::Refused);
    let mut held = b.hold_commands(Command::is_change);
    let request = |is_undo: bool| BulkRequest {
        is_undo,
        operation: BulkOperation::SetLabel {
            label_id: SystemLabel::Inbox.into(),
            applied: is_undo,
        },
        threads: vec![key(&me, "1"), key(&other, "1")],
    };
    let sending = tokio::spawn(world.engine.bulk_mutate_threads(request(false)));
    held.reached_by(1).await;
    settle().await;
    assert!(!sending.is_finished());
    assert_eq!(
        world.column::<String>("SELECT account_id FROM mail_changes WHERE done_at IS NULL"),
        [other.as_str()]
    );
    assert_eq!(failures(&world), 0);
    let undo = tokio::spawn(world.engine.bulk_mutate_threads(request(true)));
    settle().await;
    held.release();
    assert_eq!(
        sending.await.expect("no panic").expect("it is done").failed,
        [key(&me, "1")]
    );
    assert!(
        undo.await
            .expect("no panic")
            .expect("it is done")
            .failed
            .is_empty()
    );
    world.catch_up().await;
    assert_eq!(labels(), before);
}

/// Providers lock an account out for that.
#[tokio::test(start_paused = true)]
async fn another_change_does_not_repeat_a_refused_sign_in() {
    let world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&tries);
    server.drop_connections();
    server.fail_commands(move |command| {
        if matches!(command, Command::SignIn { .. }) {
            counted.fetch_add(1, Ordering::Relaxed);
        }

        Some(Failure::SignInRefused)
    });

    drop(trash(&world, "1"));
    settle().await;
    let before = tries.load(Ordering::Relaxed);
    assert!(before > 0);

    drop(trash(&world, "2"));
    settle().await;
    assert_eq!(world.column::<i64>(CHANGES), [2]);
    assert_eq!(tries.load(Ordering::Relaxed), before);
}

/// However often a busy server put it off before.
#[tokio::test(start_paused = true)]
async fn a_change_is_not_given_up_while_offline() {
    let mut world = world().await;
    let me = account("me@example.com");
    let server = world.server(&me).clone();
    go_offline(&server);
    drop(trash(&world, "1"));
    settle().await;
    world.reopen().await;
    world.execute("UPDATE mail_changes SET attempts=19");
    server.clear_hooks();
    server.fail_next(
        Command::is_change,
        Failure::Throttled {
            retry_after: Some(Duration::from_secs(30)),
        },
    );
    world.engine.start().await;
    settle().await;
    assert_eq!(
        world.column::<i64>("SELECT attempts FROM mail_changes"),
        [20]
    );
    go_offline(&server);
    tokio::time::advance(Duration::from_secs(35)).await;
    settle().await;
    assert_eq!(world.column::<i64>(CHANGES), [1]);
}
