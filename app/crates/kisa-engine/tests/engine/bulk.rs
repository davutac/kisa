use kisa_contracts::{BulkOperation, BulkRequest, MAX_BULK_THREADS, Mailbox, ThreadKey};
use kisa_demo::server::{Command, Failure};
use kisa_engine::EngineError;

use crate::support::mail::{ALL_MAIL, Mail, gmail};
use crate::support::{World, account, key};

const INBOX: &[&str] = &["\\Inbox"];

fn request(operation: BulkOperation, threads: Vec<ThreadKey>) -> BulkRequest {
    BulkRequest {
        is_undo: false,
        operation,
        threads,
    }
}

/// Both accounts hold a conversation with the same id, and only one server answers.
#[tokio::test(start_paused = true)]
async fn keeps_the_same_conversation_id_in_two_accounts_apart() {
    let (one, two) = (account("a@example.com"), account("b@example.com"));
    let world = World::new([gmail(&one), gmail(&two)]);

    for id in [&one, &two] {
        Mail::new("7").deliver_to_gmail(world.server(id), INBOX);
    }
    world.engine.start().await;
    world.catch_up().await;
    world
        .server(&two)
        .fail_commands(|command| command.is_change().then_some(Failure::Dropped));

    let result = world
        .engine
        .bulk_mutate_threads(request(
            BulkOperation::Trash,
            vec![key(&one, "7"), key(&two, "7"), key(&one, "7")],
        ))
        .await
        .expect("a valid selection");

    assert_eq!(result.succeeded, [key(&one, "7")]);
    assert_eq!(result.failed, [key(&two, "7")]);
    assert_eq!(world.inbox(&one).await.len(), 0);
    assert_eq!(world.inbox(&two).await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn refuses_a_selection_of_none_or_too_many() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);

    for count in [0, MAX_BULK_THREADS + 1] {
        let refused = world
            .engine
            .bulk_mutate_threads(request(BulkOperation::Trash, vec![key(&me, "7"); count]))
            .await;

        assert_eq!(refused, Err(EngineError::SelectionSize));
    }
    assert_eq!(
        EngineError::SelectionSize.to_string(),
        "Select between 1 and 5000 conversations"
    );
}

#[tokio::test(start_paused = true)]
async fn changes_every_conversation_in_rounds_and_the_failed_round_alone_fails() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);
    let ids: Vec<String> = (1000..1450).map(|id| id.to_string()).collect();

    for id in &ids {
        Mail::new(id).deliver_to_gmail(server, INBOX);
    }
    world.engine.start().await;
    world.catch_up().await;
    server.record_commands();
    let mut round = 0;
    server.fail_commands(move |command| {
        round += usize::from(command.is_change());

        (command.is_change() && round == 2).then_some(Failure::Refused)
    });

    let keys: Vec<_> = ids.iter().map(|id| key(&me, id)).collect();
    let read = BulkOperation::SetReadState { is_unread: false };
    let result = world
        .engine
        .bulk_mutate_threads(request(read, keys.clone()))
        .await
        .expect("a valid selection");

    assert_eq!(result.succeeded, [&keys[..200], &keys[400..]].concat());
    assert_eq!(result.failed, keys[200..400]);
    let rounds: Vec<usize> = server
        .commands()
        .iter()
        .filter_map(|command| match command {
            Command::SetFlags { uids, .. } => Some(uids.len()),
            _ => None,
        })
        .collect();
    // The server carried out all but the one it refused.
    assert_eq!(rounds, [200, 50]);
    // What it says of each is what the server has.
    let unread = world.column::<String>(
        "SELECT thread_id FROM mail_threads WHERE is_unread = 1 ORDER BY thread_id",
    );
    assert_eq!(unread, ids[200..400]);
}

#[tokio::test(start_paused = true)]
async fn a_conversation_of_only_the_users_own_mail_fails_alone_when_reporting_spam() {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    let server = world.server(&me);

    for id in ["1", "2", "3"] {
        let labels: &[&str] = if id == "2" { &["\\Sent"] } else { INBOX };
        Mail::new(id).deliver_to_gmail(server, labels);
    }
    world.engine.start().await;
    world.catch_up().await;

    let keys: Vec<_> = ["1", "2", "3"].map(|id| key(&me, id)).into();
    let result = world
        .engine
        .bulk_mutate_threads(request(BulkOperation::MoveToSpam, keys.clone()))
        .await
        .expect("a valid selection");

    assert_eq!(result.failed, [keys[1].clone()]);
    assert_eq!(result.succeeded, [keys[0].clone(), keys[2].clone()]);
    assert_eq!(world.listed(&[&me], Mailbox::Spam).await.len(), 2);

    // Nothing to report is nothing to ask a server.
    server.record_commands();
    let result = world
        .engine
        .bulk_mutate_threads(request(BulkOperation::MoveToSpam, vec![keys[1].clone()]))
        .await
        .expect("a valid selection");
    assert_eq!(result.failed, [keys[1].clone()]);
    assert!(
        !server
            .commands()
            .iter()
            .any(|command| command.path() == Some(ALL_MAIL) && command.is_change())
    );
}
