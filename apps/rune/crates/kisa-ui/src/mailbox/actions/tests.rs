use super::*;
use crate::scenes::started;
use kisa_contracts::{ThreadPageRequest, ThreadSummary};
use kisa_fake::{FakeKisaService, Method, Scenario};
use std::sync::{Arc, Mutex};

/// What the engine itself lists in one account's Inbox, without the changes still pending here.
fn inbox(ui: &Ui, account: usize) -> Vec<ThreadSummary> {
    let request = ThreadPageRequest {
        account_ids: vec![ui.data.accounts.ids().remove(account)],
        ..ThreadPageRequest::default()
    };
    let found = Arc::new(Mutex::new(Vec::new()));
    let answer = Arc::clone(&found);
    ui.service().list_cached_thread_page(
        request,
        Box::new(move |reply| {
            *answer.lock().expect("not poisoned") = reply.expect("a page").threads;
        }),
    );
    let threads = std::mem::take(&mut *found.lock().expect("not poisoned"));
    assert!(!threads.is_empty(), "the account has mail");
    threads
}

fn keys(threads: &[ThreadSummary]) -> Vec<ThreadKey> {
    threads.iter().map(ThreadSummary::key).collect()
}

fn count_of(fake: &FakeKisaService, method: Method) -> usize {
    let calls = fake.calls();
    calls.iter().filter(|call| call.method == method).count()
}

#[test]
fn an_action_and_its_undo_stay_in_the_account_they_were_for() {
    let (mut ui, _fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let first = keys(&inbox(&ui, 0));
    let second = keys(&inbox(&ui, 1));
    assert_eq!(first[0].thread_id, second[0].thread_id, "the ids collide");

    act(&mut ui, MAIN, Action::Archive, first[0].clone(), tx);
    ui.settle(tx);
    assert!(!keys(&inbox(&ui, 0)).contains(&first[0]));
    assert_eq!(keys(&inbox(&ui, 1)), second);

    undo::take(&mut ui, MAIN, None, tx);
    ui.settle(tx);
    assert_eq!(keys(&inbox(&ui, 0)), first);
    assert_eq!(keys(&inbox(&ui, 1)), second);
}

#[test]
fn undo_before_the_answer_waits_for_it() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let before = keys(&inbox(&ui, 0));
    fake.hold(Method::TrashThread);

    act(&mut ui, MAIN, Action::Trash, before[0].clone(), tx);
    undo::take(&mut ui, MAIN, None, tx);
    ui.settle(tx);
    assert_eq!(count_of(&fake, Method::BulkMutateThreads), 0);

    fake.release(Method::TrashThread);
    ui.settle(tx);
    assert_eq!(count_of(&fake, Method::BulkMutateThreads), 1);
    assert_eq!(keys(&inbox(&ui, 0)), before);
    assert!(ui.runs.open.is_empty());
}

#[test]
fn undoing_what_failed_sends_nothing() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let before = keys(&inbox(&ui, 0));
    fake.hold(Method::ReportThreadSpam);
    fake.fail_next(Method::ReportThreadSpam, "Could not report email as spam");

    act(&mut ui, MAIN, Action::ReportSpam, before[0].clone(), tx);
    undo::take(&mut ui, MAIN, None, tx);
    fake.release(Method::ReportThreadSpam);
    ui.settle(tx);

    // The inverse would move mail to the inbox that never left where it was.
    assert_eq!(count_of(&fake, Method::BulkMutateThreads), 0);
    assert_eq!(keys(&inbox(&ui, 0)), before);
}

#[test]
fn undo_reverses_only_the_conversations_that_changed() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let threads = keys(&inbox(&ui, 0));
    fake.hold(Method::BulkMutateThreads);
    act(&mut ui, MAIN, Action::Trash, threads.clone(), tx);

    let result = BulkResult {
        failed: vec![threads[0].clone()],
        succeeded: threads[1..].to_vec(),
    };
    answered(&mut ui, 1, Ok(result), tx);
    fake.clear_calls();
    undo::take(&mut ui, MAIN, None, tx);

    let calls = fake.calls();
    let request = BulkRequest {
        operation: kisa_contracts::BulkOperation::MoveToInbox,
        threads: threads[1..].to_vec(),
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].request, format!("{request:?}"));
}

#[test]
fn deleting_for_good_waits_for_a_yes() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let threads = keys(&inbox(&ui, 0));
    confirm_delete_forever(&mut ui, MAIN, threads[0].clone(), "Subject");
    ui.settle(&mut Tx::default());
    assert!(
        ui.window(MAIN)
            .is_some_and(|window| window.confirms.is_open())
    );
    assert_eq!(count_of(&fake, Method::DeleteThreadForever), 0);
}
