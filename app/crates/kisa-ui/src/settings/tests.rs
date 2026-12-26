//! What must not leak, get lost or reach another account.

use super::account::signature::testing as signature;
use super::*;
use crate::scenes::started;
use crate::windows::MAIN;
use kisa_contracts::{EmailSignature, ImportFileKind};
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

    open(&mut ui, Some(Page::Writing), &mut tx);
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
}
