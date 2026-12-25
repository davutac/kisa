//! What must not leak, get lost or reach another account.

use super::account::signature::testing as signature;
use super::*;
use crate::scenes::started;
use crate::windows::MAIN;
use kisa_contracts::{EmailSignature, ImportFileKind, UserError};
use kisa_fake::{FakeKisaService, Method, Scenario};
use std::path::Path;

fn requests(fake: &FakeKisaService, method: Method) -> Vec<String> {
    let calls = fake.calls().into_iter();
    calls
        .filter(|call| call.method == method)
        .map(|call| call.request)
        .collect()
}

/// The settings at the page of the first of two accounts whose mail has the same ids.
fn at_first_account() -> (Ui, FakeKisaService, Tx, [AccountId; 2]) {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let mut tx = Tx::default();
    let ids = ui.data.accounts.ids();
    let accounts = [ids[0].clone(), ids[1].clone()];
    open(&mut ui, Some(Page::Account(accounts[0].clone())), &mut tx);
    ui.settle(&mut tx);
    fake.clear_calls();
    (ui, fake, tx, accounts)
}

fn name_of(ui: &Ui, account_id: &AccountId) -> Option<String> {
    let account = ui.data.accounts.get(account_id);
    account.and_then(|account| account.display_name.clone())
}

fn signature_of(ui: &Ui, account_id: &AccountId) -> EmailSignature {
    ui.data.account_settings.of(account_id).email_signature
}

#[test]
fn a_typed_name_is_saved_for_its_account_when_the_page_goes() {
    let (mut ui, fake, mut tx, [first, second]) = at_first_account();
    let before = name_of(&ui, &second);

    account::name::type_name(&mut ui, "Ada\tL");
    choose(&mut ui, Page::Account(second.clone()), &mut tx);
    ui.settle(&mut tx);

    assert_eq!(name_of(&ui, &first).as_deref(), Some("Ada L"));
    assert_eq!(name_of(&ui, &second), before);
    assert_eq!(
        requests(&fake, Method::UpdateAccountName),
        [first.to_string()]
    );
}

#[test]
fn a_name_typed_while_another_is_saved_is_saved_after_it() {
    let (mut ui, fake, mut tx, [first, _]) = at_first_account();
    fake.hold(Method::UpdateAccountName);
    account::name::type_name(&mut ui, "One");
    account::name::save_typed(&mut ui);
    account::name::type_name(&mut ui, "Two");
    close(&mut ui, &mut tx);
    fake.release(Method::UpdateAccountName);
    ui.settle(&mut tx);

    assert_eq!(name_of(&ui, &first).as_deref(), Some("Two"));
}

#[test]
fn a_confirmed_disconnect_reaches_the_account_it_named() {
    let (mut ui, fake, mut tx, [first, second]) = at_first_account();
    account::disconnect::ask(&mut ui, first.clone());
    // The page changes under the question.
    choose(&mut ui, Page::Account(second.clone()), &mut tx);
    account::disconnect::answered(&mut ui, first.clone(), false);
    ui.settle(&mut tx);
    assert!(requests(&fake, Method::DisconnectAccount).is_empty());

    account::disconnect::answered(&mut ui, first.clone(), true);
    ui.settle(&mut tx);
    assert_eq!(
        requests(&fake, Method::DisconnectAccount),
        [first.to_string()]
    );
    assert_eq!(ui.data.accounts.ids(), std::slice::from_ref(&second));
    assert_eq!(page(&ui), &Page::Account(second));
}

#[test]
fn the_page_of_a_disconnected_account_is_forgotten() {
    let (mut ui, _fake, mut tx, [first, _]) = at_first_account();
    account::name::type_name(&mut ui, "Too late");
    account::disconnect::answered(&mut ui, first, true);
    ui.settle(&mut tx);

    assert_eq!(ui.main().settings.page, Page::General);
    assert!(!is_blocking(&ui));
}

#[test]
fn a_signature_is_saved_for_the_account_it_was_opened_for() {
    let (mut ui, fake, mut tx, [first, second]) = at_first_account();
    let before = signature_of(&ui, &second);
    signature::open(&mut ui, &first);
    signature::type_name(&mut ui, "Ada of the first");
    signature::save(&mut ui);
    ui.settle(&mut tx);

    let request = requests(&fake, Method::UpdateAccountSettings);
    assert_eq!(request, [format!("{MAIN:?} {first}")]);
    let EmailSignature::Structured(saved) = signature_of(&ui, &first) else {
        panic!("a card was saved");
    };
    assert_eq!(saved.name, "Ada of the first");
    assert_eq!(signature_of(&ui, &second), before);
    assert!(!signature::is_open(&mut ui));
}

#[test]
fn a_signature_survives_the_other_form_and_a_refusal() {
    let (mut ui, fake, mut tx, [first, _]) = at_first_account();
    signature::open(&mut ui, &first);
    signature::type_name(&mut ui, "Ada");
    signature::show_freeform(&mut ui, true);
    signature::type_freeform(&mut ui, "<p>Best, Ada</p>");
    signature::show_freeform(&mut ui, false);
    assert_eq!(signature::typed_name(&mut ui), "Ada");

    let refusal = UserError::from("The settings could not be saved");
    fake.fail_next(Method::UpdateAccountSettings, refusal);
    signature::save(&mut ui);
    ui.settle(&mut tx);
    assert!(signature::is_open(&mut ui));
    assert_eq!(signature::typed_name(&mut ui), "Ada");
    signature::show_freeform(&mut ui, true);
    assert!(signature::typed_freeform(&mut ui).contains("Best, Ada"));
}

/// Opens the import and gives it a recovery key.
fn import_with_key(ui: &mut Ui, tx: &mut Tx) {
    choose(ui, Page::Data, tx);
    data::import::open(ui);
    ui.settle(tx);
    let key = Path::new("/tmp/Dummy.kisa-key");
    data::import::dropped(ui, ImportFileKind::RecoveryKey, &[key.to_owned()], tx);
    ui.settle(tx);
    assert_eq!(
        data::import::key_name(ui).as_deref(),
        Some("Dummy.kisa-key")
    );
}

#[test]
fn a_recovery_key_is_gone_with_its_import() {
    let ends: [fn(&mut Ui, &mut Tx); 3] = [
        |ui, _| data::import::abandon(ui),
        |ui, tx| choose(ui, Page::General, tx),
        close,
    ];
    for end in ends {
        let (mut ui, fake, mut tx, _) = at_first_account();
        import_with_key(&mut ui, &mut tx);
        end(&mut ui, &mut tx);
        ui.settle(&mut tx);
        assert_eq!(data::import::key_name(&mut ui), None);
        // The engine has the key itself, and must drop it too.
        assert_eq!(requests(&fake, Method::CancelDatabaseImport).len(), 1);
    }
}

#[test]
fn a_late_import_session_is_ended_and_not_taken_for_a_new_one() {
    let (mut ui, fake, mut tx, _) = at_first_account();
    choose(&mut ui, Page::Data, &mut tx);
    fake.hold(Method::BeginDatabaseImport);
    data::import::open(&mut ui);
    data::import::abandon(&mut ui);
    fake.release(Method::BeginDatabaseImport);
    ui.settle(&mut tx);

    assert!(!is_blocking(&ui));
    assert_eq!(requests(&fake, Method::CancelDatabaseImport).len(), 1);
}

#[test]
fn sent_mail_is_read_only_when_asked_and_only_from_the_chosen_accounts() {
    let (mut ui, fake) = started(Scenario::Populated);
    let mut tx = Tx::default();
    ui.prefs = crate::prefs::Prefs::in_memory();
    crate::shell::offer_styles(&mut ui);
    ui.settle(&mut tx);

    open(&mut ui, Some(Page::WritingStyle), &mut tx);
    ui.settle(&mut tx);
    let ids = ui.data.accounts.ids();
    styles::testing::open_and_leave_out(&mut ui, &ids[0]);
    assert!(requests(&fake, Method::LearnWritingStyles).is_empty());

    styles::testing::start(&mut ui, &mut tx);
    ui.settle(&mut tx);
    let asked = requests(&fake, Method::LearnWritingStyles);
    assert_eq!(asked.len(), 1);
    assert!(!asked[0].contains(ids[0].as_str()));
    assert!(asked[0].contains(ids[1].as_str()));
    assert!(ui.prefs.has_answered_styles());
}

#[test]
fn the_offer_in_the_sidebar_asks_before_mail_is_read() {
    let (mut ui, fake) = started(Scenario::Populated);
    let mut tx = Tx::default();
    ask_to_learn(&mut ui, &mut tx);
    ui.settle(&mut tx);
    assert!(is_blocking(&ui), "its dialog is open");
    assert!(requests(&fake, Method::LearnWritingStyles).is_empty());
}

#[test]
fn learning_goes_on_without_its_dialog_until_it_is_stopped() {
    let (mut ui, fake) = started(Scenario::Populated);
    let mut tx = Tx::default();
    open(&mut ui, Some(Page::WritingStyle), &mut tx);
    ui.settle(&mut tx);
    fake.hold(Method::LearnWritingStyles);
    let ids = ui.data.accounts.ids();
    styles::testing::open_and_leave_out(&mut ui, &ids[0]);
    styles::testing::start(&mut ui, &mut tx);
    close(&mut ui, &mut tx);
    ui.settle(&mut tx);
    assert!(ui.data.writing_styles.is_learning());
    assert!(requests(&fake, Method::StopLearningStyles).is_empty());

    crate::shell::stop_learning(&mut ui, &mut tx);
    assert!(!ui.data.writing_styles.is_learning());
    assert_eq!(requests(&fake, Method::StopLearningStyles).len(), 1);
}
