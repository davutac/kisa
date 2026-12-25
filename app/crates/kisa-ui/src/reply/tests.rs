use super::*;
use crate::reader;
use crate::scenes::{find_thread, started};
use crate::windows::MAIN;
use kisa_contracts::{AccountId, Draft, MailThread, ThreadKey, ThreadLoadRequest};
use kisa_fake::{FakeKisaService, Method, Scenario};
use std::sync::{Arc, Mutex};

/// A started app with a conversation open whose messages and draft have been read.
fn reading(scenario: Scenario, subject: &str) -> (Ui, FakeKisaService, Tx) {
    let (mut ui, fake) = started(scenario);
    let mut tx = Tx::default();
    let key = find_thread(&ui, subject);
    open(&mut ui, key, &mut tx);
    (ui, fake, tx)
}

fn open(ui: &mut Ui, key: ThreadKey, tx: &mut Tx) {
    reader::open(ui, key.clone(), tx);
    let thread = answer(|done| {
        let request = ThreadLoadRequest {
            key,
            cached_only: true,
        };
        ui.service().load_thread(request, done);
    });
    ui.reader_mut(MAIN).thread = Some(thread);
    opened(ui, MAIN);
    ui.settle(tx);
}

/// A fake answers inside the call.
fn answer<T: Send + 'static>(ask: impl FnOnce(kisa_contracts::Done<T>)) -> T {
    let found = Arc::new(Mutex::new(None));
    let into = Arc::clone(&found);
    ask(Box::new(move |reply| {
        *into.lock().expect("no panic") = reply.ok();
    }));
    let mut found = found.lock().expect("no panic");
    found.take().expect("an answer")
}

fn stored(ui: &Ui, key: &ThreadKey) -> Option<Draft> {
    answer(|done| ui.service().load_thread_draft(MAIN, key.clone(), done))
}

fn thread(ui: &Ui) -> &MailThread {
    let reader = ui.reader(MAIN).expect("open");
    reader.thread().expect("loaded")
}

fn key(ui: &Ui) -> ThreadKey {
    ui.reader(MAIN).expect("open").key().clone()
}

fn begin(ui: &mut Ui, action: ReplyAction, tx: &mut Tx) {
    let last = thread(ui).messages.last().expect("a message").id.clone();
    start(ui, MAIN, last, action, tx);
    ui.settle(tx);
}

fn write(ui: &mut Ui, words: &str, tx: &mut Tx) {
    let letter = &mut ui.reader_mut(MAIN).reply.letter;
    letter.edit_body(|doc| doc.replace_content(&format!("<p>{words}</p>")));
    changed(ui, MAIN, tx);
}

fn count(fake: &FakeKisaService, method: Method) -> usize {
    let calls = fake.calls();
    calls.iter().filter(|call| call.method == method).count()
}

const SUBJECT: &str = "";

/// Makes the last message one between several people, one of them the account itself.
fn address_the_last_message(ui: &mut Ui) {
    let own = key(ui).account_id;
    let thread = ui.reader_mut(MAIN).thread.as_mut().expect("loaded");
    let last = thread.messages.last_mut().expect("a message");
    last.from = "Ada <ada@harbor.example>".to_owned();
    last.reply_to = Some("desk@harbor.example".to_owned());
    last.to = Some(format!("{own}, Jo <jo@harbor.example>"));
    last.cc = Some(format!(
        "Kim <kim@harbor.example>, {}",
        own.as_str().to_uppercase()
    ));
}

fn addressed(ui: &Ui) -> (Vec<String>, Vec<String>, Vec<String>) {
    let letter = &ui.reader(MAIN).expect("open").reply.letter;
    (
        letter.to.addresses.clone(),
        letter.cc.addresses.clone(),
        letter.bcc.addresses.clone(),
    )
}

#[test]
fn a_reply_goes_to_whom_the_message_asks_and_reply_all_to_everybody_else_too() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    address_the_last_message(&mut ui);
    let none = Vec::<String>::new;
    begin(&mut ui, ReplyAction::Reply, tx);
    let desk = "desk@harbor.example".to_owned();
    assert_eq!(addressed(&ui), (vec![desk.clone()], none(), none()));
    close(&mut ui, MAIN, tx);
    ui.settle(tx);

    begin(&mut ui, ReplyAction::ReplyAll, tx);
    let jo = "jo@harbor.example".to_owned();
    let kim = "kim@harbor.example".to_owned();
    assert_eq!(addressed(&ui), (vec![desk, jo], vec![kim], none()));
    close(&mut ui, MAIN, tx);
    ui.settle(tx);

    begin(&mut ui, ReplyAction::Forward, tx);
    assert_eq!(addressed(&ui), (none(), none(), none()));
}

#[test]
fn a_reply_is_from_the_account_that_has_the_conversation() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let own = ui.data.accounts.ids();
    // Both accounts have a conversation with this id.
    let first = find_thread(&ui, SUBJECT);
    let other: AccountId = own
        .into_iter()
        .find(|account_id| *account_id != first.account_id)
        .expect("two accounts");
    let second = ThreadKey {
        account_id: other.clone(),
        ..first.clone()
    };
    open(&mut ui, second.clone(), tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "From the second.", tx);
    closing(&mut ui, MAIN, tx);
    ui.settle(tx);
    let draft = stored(&ui, &second).expect("a draft");
    assert_eq!(draft.input.account_id, Some(other));
    assert!(stored(&ui, &first).is_none());
    assert_eq!(count(&fake, Method::SendThreadMessage), 0);
}

#[test]
fn closing_keeps_what_was_written_and_opens_it_the_next_time() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "Noon works.", tx);
    let key = key(&ui);
    // Before the pause in typing that saves by itself, and the state goes at once.
    reader::close(&mut ui, MAIN, tx);
    open(&mut ui, key, tx);
    let state = &ui.reader(MAIN).expect("open").reply;
    assert!(state.is_open);
    assert_eq!(state.letter.shown().text.trim(), "Noon works.");
}

#[test]
fn closing_drops_a_reply_in_which_nothing_was_written() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    begin(&mut ui, ReplyAction::Reply, tx);
    let key = key(&ui);
    assert!(stored(&ui, &key).is_some());
    closing(&mut ui, MAIN, tx);
    ui.settle(tx);
    assert!(stored(&ui, &key).is_none());
}

#[test]
fn a_new_reply_never_replaces_a_draft_that_could_not_be_read() {
    let (mut ui, fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let key = find_thread(&ui, SUBJECT);
    open(&mut ui, key.clone(), tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "Noon works.", tx);
    reader::close(&mut ui, MAIN, tx);
    ui.settle(tx);

    fake.fail_next(Method::LoadThreadDraft, "Busy");
    open(&mut ui, key.clone(), tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    let state = &ui.reader(MAIN).expect("open").reply;
    assert_eq!(state.letter.shown().text.trim(), "Noon works.");
}

#[test]
fn a_discarded_reply_is_not_written_back() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "Noon works.", tx);
    let key = key(&ui);
    session::discard(&mut ui, MAIN);
    closing(&mut ui, MAIN, tx);
    // The pause after typing ends only now.
    ui.run_jobs(MAIN, 0.0, tx);
    ui.run_jobs(MAIN, 10.0, tx);
    ui.settle(tx);
    assert!(stored(&ui, &key).is_none());
}

#[test]
fn a_reply_that_could_not_be_discarded_can_still_be_changed() {
    let (mut ui, fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    begin(&mut ui, ReplyAction::Reply, tx);
    fake.fail_next(Method::DiscardDraft, "Busy");
    session::discard(&mut ui, MAIN);
    ui.settle(tx);
    write(&mut ui, "Noon works.", tx);
    let key = key(&ui);
    closing(&mut ui, MAIN, tx);
    ui.settle(tx);
    let draft = stored(&ui, &key).expect("a draft");
    assert_eq!(draft.input.body.text.trim(), "Noon works.");
}

#[test]
fn an_older_copy_is_not_put_over_what_another_window_wrote() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    begin(&mut ui, ReplyAction::Reply, tx);
    let key = key(&ui);
    let mut elsewhere = stored(&ui, &key).expect("a draft").input;
    elsewhere.body.html = "<p>From the other window.</p>".to_owned();
    elsewhere.body.text = "From the other window.".to_owned();
    let _: Draft = answer(|done| ui.service().save_draft(MAIN, elsewhere, done));
    // Untouched here, it would be dropped; with the news on its way or read, it must not be.
    ui.settle(tx);
    closing(&mut ui, MAIN, tx);
    ui.settle(tx);
    let draft = stored(&ui, &key).expect("a draft");
    assert_eq!(draft.input.body.text.trim(), "From the other window.");
}

#[test]
fn a_reply_is_sent_once_and_its_draft_goes_with_it() {
    let (mut ui, fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    address_the_last_message(&mut ui);
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "Noon works.", tx);
    let key = key(&ui);
    run(&mut ui, MAIN, Command::ThreadComposerSend, tx);
    run(&mut ui, MAIN, Command::ThreadComposerSend, tx);
    ui.settle(tx);
    // The pause after typing ends while the message is on hold.
    ui.run_jobs(MAIN, 0.0, tx);
    ui.run_jobs(MAIN, 10.0, tx);
    assert_eq!(count(&fake, Method::SendThreadMessage), 1);
    assert!(!is_open(&ui, MAIN));
    fake.advance(std::time::Duration::from_mins(1));
    ui.settle(tx);
    assert!(stored(&ui, &key).is_none());
}

#[test]
fn undo_opens_the_reply_again() {
    let (mut ui, fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    address_the_last_message(&mut ui);
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "Noon works.", tx);
    run(&mut ui, MAIN, Command::ThreadComposerSend, tx);
    ui.settle(tx);
    crate::undo::take(&mut ui, MAIN, None, tx);
    ui.settle(tx);
    let state = &ui.reader(MAIN).expect("open").reply;
    assert!(state.is_open);
    assert_eq!(state.letter.shown().text.trim(), "Noon works.");
    fake.advance(std::time::Duration::from_mins(1));
    ui.settle(tx);
    assert_eq!(count(&fake, Method::SendThreadMessage), 1);
}

#[test]
fn nothing_is_sent_if_the_reply_cannot_be_saved_for_undo() {
    let (mut ui, fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    begin(&mut ui, ReplyAction::Reply, tx);
    write(&mut ui, "Noon works.", tx);
    fake.fail_next(Method::SaveDraft, "No room left");
    run(&mut ui, MAIN, Command::ThreadComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::SendThreadMessage), 0);
    assert!(is_open(&ui, MAIN));
    assert!(send::can_send(&ui, MAIN, false));
}

const NOTES: &str = "noon works, bring the samples";

fn notes(ui: &Ui) -> &str {
    let reply = &ui.reader(MAIN).expect("open").reply;
    &reply.letter.create.notes.text
}

#[test]
fn notes_for_ai_stay_with_the_conversation_of_their_account() {
    let (mut ui, _fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    // Both accounts have a conversation with this id.
    let first = find_thread(&ui, SUBJECT);
    let mut own = ui.data.accounts.ids();
    own.retain(|account_id| *account_id != first.account_id);
    let second = ThreadKey {
        account_id: own.remove(0),
        ..first.clone()
    };
    open(&mut ui, first.clone(), tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    create::jot_down(&mut ui, Message::Reply(MAIN), NOTES, None);

    open(&mut ui, second.clone(), tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    assert_eq!(notes(&ui), "");

    open(&mut ui, first.clone(), tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    assert_eq!(notes(&ui), NOTES);
    assert!(
        ui.reader(MAIN)
            .is_some_and(|reader| reader.reply.letter.create.is_open)
    );

    reader::close(&mut ui, MAIN, tx);
    let mut left = ui.data.accounts.all().to_vec();
    left.retain(|account| account.account_id == second.account_id);
    crate::data::accounts::set(&mut ui, left, tx);
    assert!(
        ui.reply_notes.closed.is_empty(),
        "they go with their account"
    );
}

/// Its window can stay open for a moment, and must not bring them back as it closes.
#[test]
fn notes_for_ai_go_with_their_account_in_an_open_conversation() {
    let (mut ui, _fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let key = find_thread(&ui, SUBJECT);
    crate::windows::open_conversation(&mut ui, key.clone(), tx);
    let win = ui.windows.iter().last().expect("its window").id;
    assert_ne!(win, MAIN);
    create::jot_down(&mut ui, Message::Reply(win), NOTES, None);

    let mut left = ui.data.accounts.all().to_vec();
    left.retain(|account| account.account_id != key.account_id);
    crate::data::accounts::set(&mut ui, left, tx);
    if ui.reader(win).is_some() {
        assert_eq!(ui.reader_mut(win).reply.letter.create.notes.text, "");
        create::jot_down(&mut ui, Message::Reply(win), NOTES, None);
        closing(&mut ui, win, tx);
    }
    assert!(ui.reply_notes.closed.is_empty());
}

/// Such a reply has no words of its own yet, so its draft goes. The notes are not in it.
#[test]
fn notes_for_ai_outlive_a_reply_that_closes_empty() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    let key = key(&ui);
    begin(&mut ui, ReplyAction::Reply, tx);
    create::jot_down(&mut ui, Message::Reply(MAIN), NOTES, None);
    close(&mut ui, MAIN, tx);
    ui.settle(tx);
    assert_eq!(stored(&ui, &key), None);
    assert_eq!(notes(&ui), NOTES);

    begin(&mut ui, ReplyAction::Reply, tx);
    assert_eq!(notes(&ui), NOTES);
    assert!(
        ui.reader(MAIN)
            .is_some_and(|it| it.reply.letter.create.is_open)
    );

    // Also when the conversation closes with it, and the draft goes only after that.
    open(&mut ui, key, tx);
    begin(&mut ui, ReplyAction::Reply, tx);
    assert_eq!(notes(&ui), NOTES);
}

#[test]
fn notes_for_ai_go_with_a_discarded_reply() {
    let (mut ui, _fake, mut tx) = reading(Scenario::Reference, SUBJECT);
    let tx = &mut tx;
    let key = key(&ui);
    begin(&mut ui, ReplyAction::Reply, tx);
    create::jot_down(&mut ui, Message::Reply(MAIN), NOTES, None);
    session::discard(&mut ui, MAIN);
    closing(&mut ui, MAIN, tx);
    ui.settle(tx);
    open(&mut ui, key, tx);
    assert_eq!(notes(&ui), "");
}
