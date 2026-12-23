use super::*;
use crate::scenes::started;
use kisa_contracts::{
    AccountId, AttentionReason, DraftId, DraftInput, DraftKind, HtmlAndText, KisaService,
    ScheduleRequest,
};
use kisa_fake::{FakeKisaService, Method, Scenario};
use std::time::Duration;

const HOUR: i64 = 60 * 60 * 1000;

fn key(account_id: &AccountId, draft_id: &str) -> ScheduledKey {
    ScheduledKey {
        account_id: account_id.clone(),
        draft_id: DraftId::new(draft_id).expect("an id"),
    }
}

fn schedule(fake: &FakeKisaService, key: &ScheduledKey, subject: &str, hours: i64) {
    let request = ScheduleRequest {
        key: key.clone(),
        draft: DraftInput {
            account_id: Some(key.account_id.clone()),
            attachments: Vec::new(),
            bcc: Vec::new(),
            body: HtmlAndText {
                html: "<p>See you at noon.</p>".to_owned(),
                text: "See you at noon.".to_owned(),
            },
            cc: Vec::new(),
            id: key.draft_id.clone(),
            kind: DraftKind::New,
            message_id: None,
            signature: None,
            signature_removed: false,
            subject: subject.to_owned(),
            thread_id: None,
            to: vec!["someone@example.com".to_owned()],
        },
        scheduled_at: fake.now() + hours * HOUR,
    };
    fake.schedule_mail(
        MAIN,
        request,
        Box::new(|reply| assert_eq!(reply.err(), None)),
    );
}

/// Two accounts, each with an email, on the Scheduled page.
fn with_two() -> (Ui, FakeKisaService, [ScheduledKey; 2]) {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let accounts = ui.data.accounts.ids();
    let keys = [key(&accounts[0], "one"), key(&accounts[1], "two")];
    schedule(&fake, &keys[0], "From the first", 2);
    schedule(&fake, &keys[1], "From the second", 3);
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
    schedule(&fake, &earlier, "Sooner", 1);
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
