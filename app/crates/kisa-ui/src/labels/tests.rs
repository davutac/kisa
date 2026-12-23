use super::dialog::test_support::save_as;
use super::*;
use crate::scenes::started;
use crate::windows::MAIN;
use kisa_fake::{FakeKisaService, Method, Scenario};

fn count_of(fake: &FakeKisaService, method: Method) -> usize {
    let calls = fake.calls();
    calls.iter().filter(|call| call.method == method).count()
}

fn is_asking(ui: &Ui) -> bool {
    ui.window(MAIN)
        .is_some_and(|window| window.confirms.is_open())
}

#[test]
fn a_label_is_deleted_only_after_a_yes_and_only_in_its_account() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let accounts = ui.data.accounts.ids();
    for account_id in &accounts {
        let request = Request {
            account_id: account_id.clone(),
            label: None,
            on_saved: None,
        };
        open_dialog(&mut ui, MAIN, request, tx);
        save_as(&mut ui, MAIN, "Both");
        ui.settle(tx);
    }
    let both = |ui: &Ui, account: usize| {
        let mut labels = ui.data.labels.of_user(&accounts[account]);
        labels.find(|label| label.name == "Both").cloned()
    };
    let label = both(&ui, 0).expect("it was created");

    ask_to_delete(&mut ui, MAIN, accounts[0].clone(), label.clone());
    ui.settle(tx);
    assert!(is_asking(&ui));
    delete::answered(&mut ui, MAIN, accounts[0].clone(), label.clone(), false);
    ui.settle(tx);
    assert_eq!(count_of(&fake, Method::DeleteLabel), 0);
    assert_eq!(deleting(&ui, MAIN), None);

    delete::answered(&mut ui, MAIN, accounts[0].clone(), label, true);
    ui.settle(tx);
    assert_eq!(both(&ui, 0), None);
    assert!(both(&ui, 1).is_some());
}

#[test]
fn a_new_label_goes_to_the_account_and_the_conversation_it_was_created_for() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let accounts = ui.data.accounts.ids();
    let saved = std::rc::Rc::new(std::cell::RefCell::new(None));
    let seen = std::rc::Rc::clone(&saved);
    let request = Request {
        account_id: accounts[1].clone(),
        label: None,
        on_saved: Some(Box::new(move |_, label, _| {
            *seen.borrow_mut() = Some(label.name.clone());
        })),
    };
    open_dialog(&mut ui, MAIN, request, tx);
    save_as(&mut ui, MAIN, "  Only here ");
    ui.settle(tx);

    assert_eq!(saved.borrow().as_deref(), Some("Only here"));
    assert_eq!(count_of(&fake, Method::CreateLabel), 1);
    let has = |account_id| {
        let mut labels = ui.data.labels.of_user(account_id);
        labels.any(|label| label.name == "Only here")
    };
    assert!(has(&accounts[1]));
    assert!(!has(&accounts[0]));
}

#[test]
fn a_refused_label_keeps_the_dialog_and_labels_nothing() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let request = Request {
        account_id: ui.data.accounts.ids().remove(0),
        label: None,
        on_saved: Some(Box::new(|_, _, _| panic!("nothing was saved"))),
    };
    fake.fail_next(Method::CreateLabel, "Could not create the label");
    open_dialog(&mut ui, MAIN, request, tx);
    save_as(&mut ui, MAIN, "Receipts of ours");
    ui.settle(tx);
    assert!(
        ui.window(MAIN)
            .is_some_and(|window| window.labels.is_open())
    );
}
