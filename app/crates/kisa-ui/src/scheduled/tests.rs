use super::scenes::schedule;
use super::*;
use crate::scenes::started;
use kisa_contracts::{AccountId, AttentionReason, DraftId};
use kisa_fake::{FakeKisaService, Method, Scenario};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn key(account_id: &AccountId, draft_id: &str) -> ScheduledKey {
    ScheduledKey {
        account_id: account_id.clone(),
        draft_id: DraftId::new(draft_id).expect("an id"),
    }
}

/// Two accounts, each with an email, on the Scheduled page.
fn with_two() -> (Ui, FakeKisaService, [ScheduledKey; 2]) {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let accounts = ui.data.accounts.ids();
    let keys = [key(&accounts[0], "one"), key(&accounts[1], "two")];
    schedule(&fake, &keys[0], "From the first", 2, Vec::new());
    schedule(&fake, &keys[1], "From the second", 3, Vec::new());
    nav::show_page(&mut ui, Page::Scheduled, tx);
    ui.settle(tx);
    (ui, fake, keys)
}

fn shown(ui: &Ui) -> Vec<ScheduledKey> {
    let rows = ui.main().scheduled.list.rows().iter();
    rows.map(|row| row.item.key.clone()).collect()
}

fn count_of(fake: &FakeKisaService, method: Method) -> usize {
    let calls = fake.calls();
    calls.iter().filter(|call| call.method == method).count()
}

#[test]
fn an_email_is_canceled_in_the_account_it_was_asked_for() {
    let (mut ui, _fake, [first, second]) = with_two();
    let tx = &mut Tx::default();
    assert_eq!(shown(&ui), [first.clone(), second.clone()]);

    run(&mut ui, Command::ScheduledNext, tx);
    run(&mut ui, Command::ScheduledNext, tx);
    run(&mut ui, Command::ScheduledCancel, tx);
    ui.settle(tx);
    assert_eq!(shown(&ui), [first]);
}

#[test]
fn an_email_is_discarded_only_after_a_yes_whatever_the_list_has_become() {
    let (mut ui, fake, [first, second]) = with_two();
    let tx = &mut Tx::default();
    run(&mut ui, Command::ScheduledNext, tx);
    run(&mut ui, Command::ScheduledDiscard, tx);
    ui.settle(tx);
    assert!(
        ui.window(MAIN)
            .is_some_and(|window| window.confirms.is_open())
    );
    actions::answered_discard(&mut ui, first.clone(), false);
    ui.settle(tx);
    assert_eq!(count_of(&fake, Method::DiscardScheduledMail), 0);

    // Another email came to stand where it was before the answer.
    let earlier = key(&second.account_id, "earlier");
    schedule(&fake, &earlier, "Sooner", 1, Vec::new());
    ui.settle(tx);
    actions::answered_discard(&mut ui, first.clone(), true);
    ui.settle(tx);
    assert!(!shown(&ui).contains(&first));
    assert!(shown(&ui).contains(&second));
}

#[test]
fn an_email_opens_in_the_form_with_its_own_account() {
    let (mut ui, _fake, [_, second]) = with_two();
    let tx = &mut Tx::default();
    request_open(&mut ui, second.clone());
    ui.settle(tx);
    if !is_editing(&ui) {
        open_requested(&mut ui, tx);
        ui.settle(tx);
    }
    assert_eq!(compose::scheduled_item(&ui), Some(&second));
}

#[test]
fn saving_an_email_keeps_its_notes_and_versions() {
    // It has a model to write with.
    let (mut ui, fake) = started(Scenario::Populated);
    let tx = &mut Tx::default();
    let first = key(&ui.data.accounts.ids()[0], "one");
    schedule(&fake, &first, "Beans", 2, Vec::new());
    nav::show_page(&mut ui, Page::Scheduled, tx);
    ui.settle(tx);
    request_open(&mut ui, first.clone());
    ui.settle(tx);
    if !is_editing(&ui) {
        open_requested(&mut ui, tx);
        ui.settle(tx);
    }
    let message = compose::letter::Message::New;
    compose::create::jot_down(&mut ui, message, "ask for two bags", None);
    compose::create::create(&mut ui, message);
    ui.settle(tx);
    let count = ui.main().compose.letter.versions.all().len();
    assert_eq!(count, 2);
    compose::create::jot_down(&mut ui, message, "or rather three", None);
    let words = ui.main().compose.letter.shown().html.clone();

    compose::scheduled::save(&mut ui, tx);
    ui.settle(tx);
    let compose = &ui.main().compose;
    assert_eq!(compose::scheduled_item(&ui), Some(&first));
    assert!(!compose::scheduled::is_dirty(&ui), "it was saved");
    assert_eq!(compose.letter.shown().html, words);
    assert_eq!(compose.letter.create.notes.text, "or rather three");
    assert_eq!(compose.letter.versions.all().len(), count);
}

#[test]
fn an_email_that_may_have_been_sent_is_not_sent_again_without_a_yes() {
    let (mut ui, fake, [first, _]) = with_two();
    let tx = &mut Tx::default();
    fake.fail_next_scheduled_delivery(AttentionReason::OutcomeUnknown);
    fake.advance(Duration::from_secs(2 * 60 * 60));
    ui.settle(tx);
    request_open(&mut ui, first.clone());
    ui.settle(tx);
    if !is_editing(&ui) {
        open_requested(&mut ui, tx);
        ui.settle(tx);
    }
    assert_eq!(compose::scheduled_item(&ui), Some(&first));
    fake.clear_calls();

    compose::run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count_of(&fake, Method::FinishScheduledMailEdit), 1);
    assert!(
        ui.window(MAIN)
            .is_some_and(|window| window.confirms.is_open())
    );
    assert_eq!(compose::scheduled_item(&ui), Some(&first));

    // The email waits for the answer, so nothing sends it past the question.
    compose::run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count_of(&fake, Method::FinishScheduledMailEdit), 1);
}

#[test]
fn an_answer_for_the_scope_before_does_not_reach_the_list() {
    let (mut ui, fake, [first, second]) = with_two();
    let tx = &mut Tx::default();
    fake.hold(Method::ListScheduledMailPage);
    nav::select_account(&mut ui, Some(first.account_id.clone()), tx);
    ui.settle(tx);
    nav::select_account(&mut ui, Some(second.account_id.clone()), tx);
    fake.release(Method::ListScheduledMailPage);
    ui.settle(tx);
    assert_eq!(shown(&ui), [second]);
}

#[test]
fn quitting_asks_before_edits_to_an_email_go() {
    let (mut ui, _fake, [_, second]) = with_two();
    let tx = &mut Tx::default();
    request_open(&mut ui, second);
    ui.settle(tx);
    if !is_editing(&ui) {
        open_requested(&mut ui, tx);
        ui.settle(tx);
    }
    let answer = |ui: &mut Ui, tx: &mut Tx| {
        let answer = Arc::new(Mutex::new(None));
        let into = Arc::clone(&answer);
        crate::root::prepare_to_quit(ui, tx, move |_, may_quit, _| {
            *into.lock().expect("no panic") = Some(may_quit);
        });
        *answer.lock().expect("no panic")
    };
    assert_eq!(answer(&mut ui, tx), Some(true), "nothing was changed");

    let letter = &mut ui.main_mut().compose.letter;
    letter.put_subject("Another subject");
    assert_eq!(answer(&mut ui, tx), None, "it waits for the user");
    assert!(
        ui.window(MAIN)
            .is_some_and(|window| window.confirms.is_open())
    );
}
