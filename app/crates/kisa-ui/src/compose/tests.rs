use super::*;
use crate::scenes::started;
use kisa_contracts::{Account, Draft, HtmlAndText, SignatureSnapshot, UndoSendSeconds};
use kisa_fake::{FakeKisaService, Method, Scenario};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A started app with the New email page open.
fn composing(scenario: Scenario) -> (Ui, FakeKisaService, Tx) {
    let (mut ui, fake) = started(scenario);
    let mut tx = Tx::default();
    nav::show_page(&mut ui, Page::Compose, &mut tx);
    ui.settle(&mut tx);
    (ui, fake, tx)
}

fn account(ui: &Ui, at: usize) -> AccountId {
    ui.data.accounts.ids().remove(at)
}

/// Types a whole email from the first account.
fn write(ui: &mut Ui, subject: &str, words: &str) -> kisa_contracts::DraftId {
    let sender = account(ui, 0);
    select_account(ui, sender);
    let letter = &mut ui.main_mut().compose.letter;
    letter.to.addresses = vec!["jonas@harborcoffee.example".to_owned()];
    letter.put_subject(subject);
    letter.edit_body(|doc| doc.replace_content(&format!("<p>{words}</p>")));
    letter.id.clone()
}

/// The new emails that the engine keeps for the connected accounts and for none.
fn stored(ui: &Ui) -> Vec<Draft> {
    stored_for(ui, ui.data.accounts.ids())
}

fn stored_for(ui: &Ui, accounts: Vec<AccountId>) -> Vec<Draft> {
    let found = Arc::new(Mutex::new(Vec::new()));
    let answer = Arc::clone(&found);
    // A fake answers inside the call.
    ui.service().list_stashed_drafts(
        MAIN,
        accounts,
        Box::new(move |reply| *answer.lock().expect("no panic") = reply.expect("a list")),
    );
    found.lock().expect("no panic").clone()
}

fn count(fake: &FakeKisaService, method: Method) -> usize {
    let calls = fake.calls();
    calls.iter().filter(|call| call.method == method).count()
}

fn words(ui: &Ui) -> String {
    ui.main().compose.letter.shown().text.trim().to_owned()
}

fn set_undo(ui: &mut Ui, seconds: UndoSendSeconds, tx: &mut Tx) {
    crate::data::app_settings::update(ui, |settings| settings.undo_send = seconds);
    ui.settle(tx);
}

// ---------------------------------------------------------------- Leaving

#[test]
fn leaving_waits_until_the_email_is_saved() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let id = write(&mut ui, "Beans", "Two bags, please.");
    fake.hold(Method::SaveDraft);
    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Compose, "it is not safe yet");

    fake.release(Method::SaveDraft);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    let drafts = stored(&ui);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].input.id, id);
    assert_eq!(drafts[0].input.body.text.trim(), "Two bags, please.");
    assert_eq!(drafts[0].input.account_id, Some(account(&ui, 0)));
}

#[test]
fn a_failed_save_keeps_the_page_and_the_text() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags, please.");
    fake.fail_next(Method::SaveDraft, "No room left");
    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Compose);
    assert_eq!(words(&ui), "Two bags, please.");
    assert!(!ui.main().compose.letter.is_busy(), "it can be tried again");
}

#[test]
fn what_is_typed_while_leaving_is_saved_too() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    fake.hold(Method::SaveDraft);
    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    let letter = &mut ui.main_mut().compose.letter;
    letter.edit_body(|doc| doc.replace_content("<p>Two bags. No, three.</p>"));
    fake.release(Method::SaveDraft);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert_eq!(
        stored(&ui)[0].input.body.text.trim(),
        "Two bags. No, three."
    );
}

#[test]
fn an_address_still_being_typed_is_kept_when_leaving() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    let to = &mut ui.main_mut().compose.letter.to;
    to.typing.query = rune::TextEdit::new("ada@harborcoffee.example");
    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    assert_eq!(
        stored(&ui)[0].input.to,
        ["jonas@harborcoffee.example", "ada@harborcoffee.example"]
    );
}

#[test]
fn an_empty_email_leaves_nothing_behind() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    nav::show_page(&mut ui, Page::Mailbox, &mut tx);
    ui.settle(&mut tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert_eq!(count(&fake, Method::SaveDraft), 0);
}

// ---------------------------------------------------------------- Undo and the stash

fn undone(ui: &Ui, words: &str) -> DraftInput {
    DraftInput {
        account_id: Some(account(ui, 0)),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText {
            html: format!("<p>{words}</p>"),
            text: words.to_owned(),
        },
        cc: Vec::new(),
        id: letter::new_draft_id(),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Undone".to_owned(),
        thread_id: None,
        to: vec!["jonas@harborcoffee.example".to_owned()],
    }
}

#[test]
fn undo_opens_the_message_in_an_empty_form() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Reference);
    let draft = undone(&ui, "See you at noon.");
    let id = draft.id.clone();
    reopen(&mut ui, draft, &mut tx);
    assert_eq!(ui.main().compose.letter.id, id);
    assert_eq!(words(&ui), "See you at noon.");
}

#[test]
fn undo_leaves_a_form_that_holds_another_message_alone() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let draft = undone(&ui, "See you at noon.");
    let saved = draft.clone();
    ui.service()
        .save_draft(MAIN, saved, Box::new(|reply| assert!(reply.is_ok())));
    let id = write(&mut ui, "Beans", "Two bags.");
    reopen(&mut ui, draft.clone(), tx);
    ui.settle(tx);
    assert_eq!(ui.main().compose.letter.id, id);
    assert_eq!(words(&ui), "Two bags.");
    let stashes: Vec<_> = stash::available(&ui)
        .map(|stash| stash.input.id.clone())
        .collect();
    assert_eq!(stashes, [draft.id], "it waits in the stash");
}

#[test]
fn opening_a_stash_keeps_what_the_form_held() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let first = write(&mut ui, "First", "One.");
    stash::stash(&mut ui, tx);
    ui.settle(tx);
    let second = write(&mut ui, "Second", "Two.");
    stash::open(&mut ui, &first, tx);
    ui.settle(tx);
    assert_eq!(words(&ui), "One.");
    let mut kept: Vec<_> = stored(&ui)
        .into_iter()
        .map(|draft| draft.input.id)
        .collect();
    kept.sort_by_key(|id| *id != first);
    assert_eq!(kept, [first, second], "the open one stays saved as well");
}

#[test]
fn a_stash_that_could_not_be_saved_comes_back() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    fake.fail_next(Method::SaveDraft, "No room left");
    stash::stash(&mut ui, tx);
    assert!(ui.main().compose.letter.is_empty());
    ui.settle(tx);
    assert_eq!(words(&ui), "Two bags.");
}

#[test]
fn a_stash_that_could_not_be_saved_does_not_replace_a_newer_email() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let first = write(&mut ui, "First", "One.");
    fake.hold(Method::SaveDraft);
    fake.fail_next(Method::SaveDraft, "No room left");
    stash::stash(&mut ui, tx);
    write(&mut ui, "Second", "Two.");
    fake.release(Method::SaveDraft);
    ui.settle(tx);
    assert_eq!(words(&ui), "Two.");
    stash::load(&mut ui);
    ui.settle(tx);
    let kept = stash::available(&ui).find(|stash| stash.input.id == first);
    assert_eq!(kept.expect("the only copy").input.subject, "First");
}

#[test]
fn a_discarded_email_is_not_kept() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let id = write(&mut ui, "First", "One.");
    stash::stash(&mut ui, tx);
    ui.settle(tx);
    stash::open(&mut ui, &id, tx);
    discard_now(&mut ui, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert!(stored(&ui).is_empty());
}

// ---------------------------------------------------------------- Accounts

fn without(ui: &Ui, gone: &AccountId) -> Vec<Account> {
    let accounts = ui.data.accounts.all().iter();
    accounts
        .filter(|account| account.account_id != *gone)
        .cloned()
        .collect()
}

#[test]
fn a_message_never_changes_its_sender_by_itself() {
    let (mut ui, fake, mut tx) = composing(Scenario::CollidingAccounts);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    assert!(send::can_send(&ui, false));
    let left = without(&ui, &account(&ui, 0));
    crate::data::accounts::set(&mut ui, left, tx);
    assert!(letter::sender(&ui, Place::New).is_none());
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::SendMessage), 0);

    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    let drafts = stored(&ui);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].input.account_id, None);
    assert_eq!(drafts[0].input.body.text.trim(), "Two bags.");
}

#[test]
fn a_signature_of_an_account_that_is_gone_does_not_block_the_draft() {
    let (mut ui, _fake, mut tx) = composing(Scenario::CollidingAccounts);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    let gone = account(&ui, 0);
    ui.main_mut().compose.letter.signature = Some(SignatureSnapshot {
        account_id: gone.clone(),
        html: "<p>Ada</p>".to_owned(),
        image_asset_id: None,
        image_content_id: None,
        text: "Ada".to_owned(),
    });
    let left = without(&ui, &gone);
    crate::data::accounts::set(&mut ui, left, tx);
    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert_eq!(stored(&ui)[0].input.signature, None);
}

#[test]
fn the_last_account_takes_no_unsent_email_with_it() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let accounts = ui.data.accounts.ids();
    let first = write(&mut ui, "First", "One.");
    stash::stash(&mut ui, tx);
    let second = write(&mut ui, "Second", "Two.");
    // The first is still on its way when the page goes.
    crate::data::accounts::set(&mut ui, Vec::new(), tx);
    ui.settle(tx);
    let mut kept: Vec<_> = stored_for(&ui, accounts)
        .into_iter()
        .map(|draft| draft.input.id)
        .collect();
    kept.sort_by_key(|id| *id != first);
    assert_eq!(kept, [first, second]);
}

// ---------------------------------------------------------------- Sending

/// Mod+Enter takes the suggestion that is lit, as Tab does. A name left behind in the field goes to
/// nobody: guessing whom it meant could send the email to the wrong person.
#[test]
fn only_a_lit_suggestion_is_sent_to() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    let to = &mut ui.main_mut().compose.letter.to;
    to.addresses.clear();
    to.typing.query = rune::TextEdit::new("jon");
    to.typing.open();
    people::typed(&mut ui, Place::New, people::Field::To);
    ui.settle(tx);

    ui.main_mut().compose.letter.to.typing.close();
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::SendMessage), 0);

    ui.main_mut().compose.letter.to.typing.open();
    assert!(people::commit_all(&mut ui, Place::New, true, tx));
    assert_eq!(
        ui.main().compose.letter.to.addresses,
        ["jonas@harborcoffee.example"]
    );
}

#[test]
fn an_email_is_sent_once_and_as_written() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let id = write(&mut ui, "Beans", "Two bags.");
    let compose = &mut ui.main_mut().compose;
    compose.letter.cc.addresses = vec!["cc@harborcoffee.example".to_owned()];
    compose.letter.bcc.addresses = vec!["bcc@harborcoffee.example".to_owned()];
    let draft = letter::draft(&ui, Message::New).expect("a draft");
    let message = send::to_message(draft.clone(), Vec::new()).expect("it has a sender");
    assert_eq!(message.account_id, account(&ui, 0));
    assert_eq!(message.to, ["jonas@harborcoffee.example"]);
    assert_eq!(message.cc, ["cc@harborcoffee.example"]);
    assert_eq!(message.bcc, ["bcc@harborcoffee.example"]);
    assert_eq!(message.subject, "Beans");
    assert_eq!(message.body, draft.body);

    run(&mut ui, Command::ComposerSend, tx);
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert_eq!(count(&fake, Method::SendMessage), 1);
    let call = fake
        .calls()
        .into_iter()
        .find(|call| call.method == Method::SendMessage);
    assert!(call.expect("a send").request.contains(id.as_str()));

    fake.advance(Duration::from_mins(1));
    ui.settle(tx);
    assert!(
        stored(&ui).is_empty(),
        "a sent email invites no second send"
    );
}

#[test]
fn nothing_is_sent_if_its_draft_cannot_be_saved_for_undo() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    fake.fail_next(Method::SaveDraft, "No room left");
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::SendMessage), 0);
    assert_eq!(nav::page(&ui), Page::Compose);
    assert_eq!(words(&ui), "Two bags.");
    assert!(send::can_send(&ui, false));
}

#[test]
fn a_send_without_a_delay_that_fails_keeps_the_email() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    set_undo(&mut ui, UndoSendSeconds::S0, tx);
    write(&mut ui, "Beans", "Two bags.");
    fake.fail_next(Method::SendMessage, "The server is busy");
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(words(&ui), "Two bags.");

    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert!(stored(&ui).is_empty());
}

#[test]
fn text_that_is_no_address_holds_the_email_back() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    let to = &mut ui.main_mut().compose.letter.to;
    to.typing.query = rune::TextEdit::new("ada@harbor, and Jo");
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::SendMessage), 0);
    assert_eq!(count(&fake, Method::SaveDraft), 0);
    assert_eq!(ui.main().compose.letter.to.addresses.len(), 1);
}

#[test]
fn a_scheduled_email_is_not_a_stash_as_well() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags.");
    let at = ui.clock.now() + 3_600_000;
    schedule::pick(&mut ui, at, tx);
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::ScheduleMail), 1);
    assert_eq!(count(&fake, Method::SendMessage), 0);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert!(stored(&ui).is_empty());
}

// ---------------------------------------------------------------- Writing with AI

const NOTES: &str = "tell jonas the boards are ready";

#[test]
fn the_keys_that_send_write_the_email_while_the_notes_are_open() {
    let (mut ui, fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    set_undo(&mut ui, UndoSendSeconds::S0, tx);
    write(&mut ui, "Beans", "Two bags, please.");
    create::jot_down(&mut ui, Message::New, "", None);
    for command in [Command::ComposerSend, Command::ComposerSchedule] {
        assert!(!enabled(&ui, command), "there is nothing to write");
    }

    create::jot_down(&mut ui, Message::New, NOTES, None);
    run(&mut ui, Command::ComposerSend, tx);
    ui.settle(tx);
    assert_eq!(count(&fake, Method::GenerateEmail), 1);
    assert_eq!(count(&fake, Method::SendMessage), 0);
    assert_ne!(words(&ui), "Two bags, please.");
    assert!(!create::is_asking(&ui, Message::New), "they send again");
}

#[test]
fn what_the_user_wrote_outlives_what_ai_writes() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags, please.");
    create::jot_down(&mut ui, Message::New, NOTES, None);
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    assert_ne!(words(&ui), "Two bags, please.");
    assert_eq!(ui.main().compose.letter.subject.text, "Beans");

    versions::select(&mut ui, Message::New, versions::VersionId::Original, tx);
    assert_eq!(words(&ui), "Two bags, please.");
}

#[test]
fn an_email_changed_while_ai_writes_is_left_alone() {
    let (mut ui, fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    create::jot_down(&mut ui, Message::New, NOTES, None);
    fake.hold(Method::GenerateEmail);
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    write(&mut ui, "Beans", "Two bags, please.");
    fake.release(Method::GenerateEmail);
    ui.settle(tx);
    assert_eq!(words(&ui), "Two bags, please.");
    assert_eq!(ui.main().compose.letter.subject.text, "Beans");
}

#[test]
fn a_late_text_is_not_put_into_another_email() {
    let (mut ui, fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    create::jot_down(&mut ui, Message::New, NOTES, None);
    fake.hold(Method::GenerateEmail);
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    discard_now(&mut ui, tx);
    ui.settle(tx);

    nav::show_page(&mut ui, Page::Compose, tx);
    ui.settle(tx);
    fake.release(Method::GenerateEmail);
    ui.settle(tx);
    assert!(ui.main().compose.letter.is_empty());
}

#[test]
fn an_edited_version_is_kept_when_another_takes_its_place() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    let has = |ui: &mut Ui, text: &str, tx: &mut Tx| {
        let versions = ui.main().compose.letter.versions.all();
        let ids: Vec<_> = versions.iter().map(|version| version.id).collect();
        ids.into_iter().any(|id| {
            versions::select(ui, Message::New, id, tx);
            words(ui) == text
        })
    };
    create::jot_down(&mut ui, Message::New, NOTES, None);
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    write(&mut ui, "My beans", "Edited before another style.");
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    assert_ne!(words(&ui), "Edited before another style.");
    assert!(has(&mut ui, "Edited before another style.", tx));
    assert_eq!(ui.main().compose.letter.subject.text, "My beans");

    write(&mut ui, "My beans", "Edited before choosing.");
    let count = ui.main().compose.letter.versions.all().len();
    assert!(has(&mut ui, "Edited before another style.", tx));
    assert!(has(&mut ui, "Edited before choosing.", tx));
    let versions = ui.main().compose.letter.versions.all();
    assert_eq!(versions.len(), count + 1, "going back and forth adds none");
}

#[test]
fn a_version_nobody_waits_for_holds_nothing_up_and_does_not_come() {
    let (mut ui, fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags, please.");
    create::jot_down(&mut ui, Message::New, NOTES, None);
    fake.hold(Method::GenerateEmail);
    let ask_and_dismiss = |ui: &mut Ui, tx: &mut Tx| {
        create::create(ui, Message::New);
        ui.settle(tx);
        assert!(!enabled(ui, Command::ComposerSend));
        let id = ui.main().compose.letter.versions.all().last();
        let id = id.expect("the one that is loading").id;
        versions::dismiss(ui, Message::New, id, tx);
        assert!(!ui.main().compose.letter.is_busy());
        create::close(ui, Message::New, tx);
        assert!(enabled(ui, Command::ComposerSend));
    };
    ask_and_dismiss(&mut ui, tx);
    ask_and_dismiss(&mut ui, tx);
    // The next one has the number of those before it. Their answers are not for it.
    fake.release(Method::GenerateEmail);
    ui.settle(tx);
    assert_eq!(words(&ui), "Two bags, please.");
    assert!(ui.main().compose.letter.versions.all().is_empty());
}

#[test]
fn notes_do_not_go_without_a_yes() {
    let asks = |ui: &Ui| ui.window(MAIN).is_some_and(|main| main.confirms.is_open());
    let ways_out: [fn(&mut Ui, &mut Tx); 4] = [
        |ui, tx| run(ui, Command::ComposerClose, tx),
        |ui, tx| run(ui, Command::ComposerDiscard, tx),
        |ui, tx| nav::show_page(ui, Page::Mailbox, tx),
        |ui, tx| {
            crate::root::prepare_to_quit(ui, tx, |_, _, _| panic!("nobody answered"));
        },
    ];
    for way_out in ways_out {
        let (mut ui, _fake, mut tx) = composing(Scenario::Populated);
        let tx = &mut tx;
        create::jot_down(&mut ui, Message::New, NOTES, None);
        create::close(&mut ui, Message::New, tx);
        way_out(&mut ui, tx);
        ui.settle(tx);
        assert!(asks(&ui));
        assert_eq!(nav::page(&ui), Page::Compose);
        assert_eq!(ui.main().compose.letter.create.notes.text, NOTES);
    }

    let (mut ui, _fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    write(&mut ui, "Beans", "Two bags, please.");
    create::jot_down(&mut ui, Message::New, NOTES, None);
    run(&mut ui, Command::ComposerStash, tx);
    ui.settle(tx);
    assert!(asks(&ui));
    assert_eq!(words(&ui), "Two bags, please.");
}

#[test]
fn notes_that_became_an_email_need_no_question() {
    let (mut ui, _fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    let before = stored(&ui).len();
    create::jot_down(&mut ui, Message::New, NOTES, None);
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    run(&mut ui, Command::ComposerClose, tx);
    ui.settle(tx);
    assert_eq!(nav::page(&ui), Page::Mailbox);
    assert_eq!(stored(&ui).len(), before + 1);
}

#[test]
fn notes_are_back_after_a_failure() {
    let (mut ui, fake, mut tx) = composing(Scenario::Populated);
    let tx = &mut tx;
    create::jot_down(&mut ui, Message::New, NOTES, None);
    fake.fail_next(Method::GenerateEmail, "Could not write the email");
    create::create(&mut ui, Message::New);
    ui.settle(tx);
    assert!(create::is_asking(&ui, Message::New));
    let letter = &ui.main().compose.letter;
    assert_eq!(letter.create.notes.text, NOTES);
    assert!(letter.create.has_unused_notes());
    assert!(!letter.is_busy());
}

#[test]
fn quitting_while_ai_writes_saves_the_email() {
    let (mut ui, fake, mut tx) = composing(Scenario::Reference);
    let tx = &mut tx;
    let has_quit = Arc::new(Mutex::new(false));
    write(&mut ui, "Beans", "Two bags, please.");
    fake.hold(Method::CleanupEmailDraft);
    clean::clean(&mut ui, Message::New);
    ui.settle(tx);
    let quits = Arc::clone(&has_quit);
    crate::root::prepare_to_quit(&mut ui, tx, move |_, may_quit, _| {
        *quits.lock().expect("no panic") = may_quit;
    });
    ui.settle(tx);
    assert!(*has_quit.lock().expect("no panic"));
    let drafts = stored(&ui);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].input.body.text.trim(), "Two bags, please.");
}
