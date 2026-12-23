use std::sync::atomic::Ordering;

use kisa_contracts::KisaEvent;
use kisa_demo::server::{Command, Delivery, Failure};
use kisa_engine::EngineError;

use crate::support::mail::{Mail, TRASH, code_header, folders, gmail};
use crate::support::{World, account, key, key_of};

const INBOX: &[&str] = &["\\Inbox"];

#[tokio::test(start_paused = true)]
async fn mail_an_account_already_had_is_not_news_and_neither_is_it_after_a_restart() {
    let me = account("me@example.com");
    let mut world = World::new([gmail(&me)]);
    Mail::new("1").deliver_to_gmail(world.server(&me), INBOX);
    world.engine.start().await;
    world.catch_up().await;
    assert!(world.app.notifier.shown().is_empty());

    Mail::new("2").deliver_to_gmail(world.server(&me), INBOX);
    world.catch_up().await;
    world.restart().await;
    world.catch_up().await;

    assert_eq!(world.app.notifier.shown_ids(), ["2"]);
}

#[tokio::test(start_paused = true)]
async fn only_unread_inbox_mail_is_news_and_only_where_the_user_wants_to_know() {
    let (me, quiet) = (account("me@example.com"), account("quiet@example.com"));
    let world = World::synced([gmail(&me), gmail(&quiet)]).await;
    world.execute(
        "INSERT INTO account_settings (account_email, notifications_enabled, updated_at)
         VALUES ('quiet@example.com', 0, 1)",
    );

    for id in [&me, &quiet] {
        let server = world.server(id);
        Mail {
            flags: &["\\Seen"],
            ..Mail::new("1")
        }
        .deliver_to_gmail(server, INBOX);
        Mail::new("2").deliver_to_gmail(server, &[]);
        Mail {
            body: "it's &lt;here&gt; &amp; now",
            ..Mail::new("3")
        }
        .deliver_to_gmail(server, INBOX);
    }
    world.catch_up().await;

    let shown = world.app.notifier.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].account_id, me);
    assert_eq!(shown[0].message_id, "3");
    assert_eq!(shown[0].snippet, "it's <here> & now");
}

/// The first notification already has to be right: it cannot be taken back once it is shown.
#[tokio::test(start_paused = true)]
async fn a_code_in_the_text_is_read_before_the_first_alert_and_kept_out_of_it() {
    let me = account("me@example.com");
    let world = World::synced([gmail(&me)]).await;
    let server = world.server(&me);
    Mail {
        body: "<p>Your sign-in code is 654321.</p>",
        subject: "Sign in",
        ..Mail::new("1")
    }
    .deliver_to_gmail(server, INBOX);
    Mail {
        body: "<p>Order number</p><h2>456789</h2>",
        later: 1,
        subject: "Your order",
        ..Mail::new("2")
    }
    .deliver_to_gmail(server, INBOX);
    world.catch_up().await;

    let mut shown = world.app.notifier.shown();
    shown.sort_by(|one, other| one.message_id.cmp(&other.message_id));
    assert_eq!(shown.len(), 2);
    assert!(shown[0].has_one_time_code);
    assert_eq!((&*shown[0].subject, &*shown[0].snippet), ("", ""));
    assert!(!shown[1].has_one_time_code);
    assert_eq!(shown[1].snippet, "Order number 456789");
}

#[tokio::test(start_paused = true)]
async fn mail_whose_text_could_not_be_fetched_is_still_announced_without_its_words() {
    let me = account("me@example.com");
    let world = World::synced([gmail(&me)]).await;
    let server = world.server(&me);
    // With its text read this is an order's number. Without it, it could be a code.
    Mail {
        subject: "Order 654321 confirmed",
        ..Mail::new("1")
    }
    .deliver_to_gmail(server, INBOX);
    server.fail_next(
        |command| matches!(command, Command::Fetch { fields, .. } if !fields.sections.is_empty()),
        Failure::Dropped,
    );
    world.catch_up().await;

    let shown = world.app.notifier.shown();
    assert_eq!(shown.len(), 1);
    assert_eq!((&*shown[0].subject, &*shown[0].snippet), ("", ""));
}

/// What earlier mailboxes saved is known to the next pass, so the failing one must announce it.
#[tokio::test(start_paused = true)]
async fn mail_saved_before_a_pass_failed_is_shown_and_announced_once() {
    let me = account("me@example.com");
    let world = World::synced([folders(&me)]).await;
    let server = world.server(&me);
    Mail::new("new").deliver(server, "INBOX");
    server.fail_next(|command| command.path() == Some("Junk"), Failure::Dropped);
    world.catch_up().await;
    world.catch_up().await;

    assert_eq!(world.app.notifier.shown().len(), 1);
    assert_eq!(world.inbox(&me).await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn only_conversations_that_are_new_as_a_whole_are_labelled_automatically() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;

    Mail {
        thread: Some("1"),
        ..Mail::new("2")
    }
    .deliver_to_gmail(server, INBOX);
    Mail::new("3").deliver_to_gmail(server, INBOX);
    Mail::new("4").deliver_to_gmail(server, &[]);
    world.catch_up().await;

    let asked = world
        .app
        .categorizer
        .asked
        .lock()
        .expect("no panic")
        .clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, me);
    assert_eq!(asked[0].1, ["3"]);
}

#[tokio::test(start_paused = true)]
async fn copies_the_latest_code_of_the_right_account_and_leaves_the_mail_unread() {
    let (one, two) = (account("a@example.com"), account("b@example.com"));
    let world = World::new([gmail(&one), gmail(&two)]);
    let deliver = |account_id, id, code, later| {
        Mail {
            headers: &[&code_header(code)],
            later,
            thread: Some("7"),
            ..Mail::new(id)
        }
        .deliver_to_gmail(world.server(account_id), INBOX);
    };
    deliver(&one, "1", "first-one", 0);
    deliver(&two, "1", "second", 0);
    world.engine.start().await;
    world.catch_up().await;
    // The row was drawn before a newer code came to the same conversation.
    deliver(&one, "2", "first-two", 1);
    world.catch_up().await;
    // One in Trash is not what the Inbox conversation offers.
    let hidden = code_header("hidden");
    world.server(&one).deliver(
        TRASH,
        Mail {
            headers: &[&hidden],
            ..Mail::new("3")
        }
        .message(),
        Delivery {
            gmail_message_id: Some("3".to_owned()),
            gmail_thread_id: Some("7".to_owned()),
            internal_date: crate::support::NOW,
            ..Delivery::default()
        },
    );
    world.catch_up().await;

    for id in [&two, &one] {
        world
            .engine
            .copy_one_time_code(&key(id, "7"))
            .await
            .expect("it is copied");
    }

    assert_eq!(world.app.shell.copied(), ["second", "first-two"]);
    assert!(world.inbox(&one).await[0].is_unread);
    let told = format!("{:?}", world.app.events.all());
    assert!(!told.contains("first-two") && !told.contains("hidden"));
}

#[tokio::test(start_paused = true)]
async fn a_code_that_cannot_be_copied_says_so_without_naming_it() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    Mail {
        headers: &[&code_header("secret-code")],
        ..Mail::new("2")
    }
    .deliver_to_gmail(server, INBOX);
    world.engine.start().await;
    world.catch_up().await;

    let none = world.engine.copy_one_time_code(&key(&me, "1")).await;
    assert_eq!(none, Err(EngineError::CodeUnavailable));

    world.app.shell.refuses_copies.store(true, Ordering::SeqCst);
    let refused = world.engine.copy_one_time_code(&key(&me, "2")).await;
    assert_eq!(
        refused.expect_err("the clipboard refuses").to_string(),
        "Could not copy one-time code"
    );
    assert!(world.app.shell.copied().is_empty());
}

/// Its conversation is the one it answers, which only its `References` header says.
#[tokio::test(start_paused = true)]
async fn a_reply_that_arrives_joins_its_conversation_and_offers_its_code() {
    let me = account("me@example.com");
    let world = World::new([folders(&me)]);
    let server = world.server(&me);
    Mail::new("first").deliver(server, "INBOX");
    world.engine.start().await;
    world.catch_up().await;
    let since = world.app.events.count();
    Mail {
        headers: &["References: <first@example.org>", &code_header("042817")],
        later: 1,
        ..Mail::new("reply")
    }
    .deliver(server, "INBOX");
    world.catch_up().await;

    let inbox = world.inbox(&me).await;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].message_count, 2);
    assert!(inbox[0].has_one_time_code);
    world
        .engine
        .copy_one_time_code(&key_of(&inbox[0]))
        .await
        .expect("it is copied");
    assert_eq!(world.app.shell.copied(), ["042817"]);
    assert!(
        world.app.events.all()[since..]
            .iter()
            .any(|event| matches!(event, KisaEvent::ThreadListUpdated { .. }))
    );
    assert_eq!(world.app.shell.badge(), 1);
}
