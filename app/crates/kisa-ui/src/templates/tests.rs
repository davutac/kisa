use super::form::test_support::write;
use super::*;
use crate::scenes::started;
use crate::windows::MAIN;
use kisa_contracts::{HtmlAndText, KisaService, TemplateId, TemplateInput};
use kisa_fake::{FakeKisaService, Method, Scenario};

/// The Templates page over two saved templates.
fn page() -> (Ui, FakeKisaService) {
    let (mut ui, fake) = started(Scenario::Populated);
    let tx = &mut Tx::default();
    nav::show_page(&mut ui, Page::Templates, tx);
    ui.settle(tx);
    (ui, fake)
}

fn id(id: &str) -> TemplateId {
    TemplateId::new(id).expect("an id")
}

const INVOICE: &str = "template-invoice";
const THANKS: &str = "template-thanks";

fn open(ui: &mut Ui, template: &str) {
    actions::choose(ui, id(template), &mut Tx::default());
    assert_eq!(ui.main().templates.open_id(), Some(&id(template)));
    assert!(!ui.main().templates.is_dirty());
}

fn edit(ui: &mut Ui, name: &str) {
    write(&mut ui.main_mut().templates, name, "<p>Another text</p>");
}

fn saved(ui: &Ui, template: &str) -> TemplateInput {
    let template = ui.data.templates.get(&id(template));
    template.expect("a saved template").input.clone()
}

fn asks(ui: &Ui) -> bool {
    ui.window(MAIN).is_some_and(|main| main.confirms.is_open())
}

/// Another window saves a template.
fn save_elsewhere(ui: &mut Ui, fake: &FakeKisaService, input: TemplateInput) {
    fake.save_template(input, Box::new(|reply| assert_eq!(reply.err(), None)));
    ui.settle(&mut Tx::default());
}

#[test]
fn a_changed_template_is_not_left_without_a_question() {
    let (mut ui, _fake) = page();
    let tx = &mut Tx::default();
    open(&mut ui, INVOICE);
    edit(&mut ui, "Invoice, new");

    nav::show_page(&mut ui, Page::Mailbox, tx);
    ui.settle(tx);
    assert!(asks(&ui));
    assert_eq!(nav::page(&ui), Page::Templates);
    assert_eq!(ui.main().templates.name.text, "Invoice, new");

    let (mut ui, _fake) = page();
    open(&mut ui, INVOICE);
    edit(&mut ui, "Invoice, new");
    actions::choose(&mut ui, id(THANKS), tx);
    assert!(asks(&ui));
    assert_eq!(ui.main().templates.open_id(), Some(&id(INVOICE)));
    assert_eq!(ui.main().templates.name.text, "Invoice, new");
}

#[test]
fn an_address_still_being_typed_counts_as_a_change_and_is_saved() {
    let (mut ui, _fake) = page();
    let tx = &mut Tx::default();
    open(&mut ui, THANKS);
    let letter = &mut ui.main_mut().templates.letter;
    letter.to.typing.query = TextEdit::new("someone@");
    assert!(ui.main().templates.is_dirty());

    actions::save(&mut ui, tx);
    ui.settle(tx);
    assert!(ui.main().templates.letter.to.is_invalid);
    assert!(saved(&ui, THANKS).to.is_empty());

    let letter = &mut ui.main_mut().templates.letter;
    letter.to.typing.query = TextEdit::new("someone@example.com");
    actions::save(&mut ui, tx);
    ui.settle(tx);
    assert_eq!(saved(&ui, THANKS).to, ["someone@example.com"]);
    assert!(!ui.main().templates.is_dirty());
}

#[test]
fn what_is_typed_while_saving_stays_and_is_still_unsaved() {
    let (mut ui, fake) = page();
    let tx = &mut Tx::default();
    open(&mut ui, INVOICE);
    edit(&mut ui, "First");
    fake.hold(Method::SaveTemplate);
    actions::save(&mut ui, tx);
    ui.settle(tx);
    ui.main_mut().templates.name = TextEdit::new("Second");
    fake.release(Method::SaveTemplate);
    ui.settle(tx);

    assert_eq!(saved(&ui, INVOICE).name, "First");
    assert_eq!(ui.main().templates.name.text, "Second");
    assert!(ui.main().templates.is_dirty());
}

#[test]
fn a_late_answer_does_not_touch_another_template() {
    let (mut ui, fake) = page();
    let tx = &mut Tx::default();
    open(&mut ui, INVOICE);
    edit(&mut ui, "Invoice, new");
    fake.hold(Method::SaveTemplate);
    actions::save(&mut ui, tx);
    ui.settle(tx);
    // The user gave the changes up for another template.
    let thanks = ui.data.templates.get(&id(THANKS)).expect("a template");
    let thanks = form::input_of(&ui, thanks);
    ui.main_mut().templates.put(thanks, false);
    fake.release(Method::SaveTemplate);
    ui.settle(tx);

    let state = &ui.main().templates;
    assert_eq!(state.open_id(), Some(&id(THANKS)));
    assert_eq!(state.name.text, "Thanks");
    assert!(!state.is_dirty());
    assert_eq!(saved(&ui, INVOICE).name, "Invoice, new");
    assert_eq!(saved(&ui, THANKS).name, "Thanks");
}

#[test]
fn a_failed_save_keeps_the_changes() {
    let (mut ui, fake) = page();
    let tx = &mut Tx::default();
    open(&mut ui, INVOICE);
    edit(&mut ui, "Invoice, new");
    fake.fail_next(Method::SaveTemplate, "The disk is full");
    actions::save(&mut ui, tx);
    ui.settle(tx);

    let state = &ui.main().templates;
    assert_eq!(state.name.text, "Invoice, new");
    assert!(state.is_dirty() && !state.is_saving);
    assert_eq!(saved(&ui, INVOICE).name, "Invoice");
}

#[test]
fn a_change_from_another_window_reaches_only_a_form_without_changes() {
    let (mut ui, fake) = page();
    open(&mut ui, INVOICE);
    let elsewhere = TemplateInput {
        name: "Theirs".to_owned(),
        body: HtmlAndText {
            html: "<p>Theirs</p>".to_owned(),
            text: "Theirs".to_owned(),
        },
        ..saved(&ui, INVOICE)
    };
    save_elsewhere(&mut ui, &fake, elsewhere.clone());
    assert_eq!(ui.main().templates.name.text, "Theirs");
    assert_eq!(ui.main().templates.letter.shown().text, "Theirs");

    edit(&mut ui, "Mine");
    let again = TemplateInput {
        name: "Theirs again".to_owned(),
        ..elsewhere
    };
    save_elsewhere(&mut ui, &fake, again);
    assert_eq!(ui.main().templates.name.text, "Mine");
    assert_eq!(ui.main().templates.letter.shown().text, "Another text");
}

#[test]
fn the_template_that_was_asked_about_is_the_one_deleted() {
    let (mut ui, _fake) = page();
    let tx = &mut Tx::default();
    open(&mut ui, INVOICE);
    actions::answered_delete(&mut ui, id(INVOICE), false);
    ui.settle(tx);
    assert!(ui.data.templates.get(&id(INVOICE)).is_some());

    open(&mut ui, THANKS);
    actions::answered_delete(&mut ui, id(INVOICE), true);
    ui.settle(tx);
    assert!(ui.data.templates.get(&id(INVOICE)).is_none());
    assert_eq!(ui.main().templates.open_id(), Some(&id(THANKS)));
    assert_eq!(ui.main().templates.name.text, "Thanks");
}
