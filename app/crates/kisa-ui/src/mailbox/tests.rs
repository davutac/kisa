use super::*;
use crate::hotkeys::Command;
use crate::nav::{self, Target};
use crate::scenes::started;
use kisa_fake::Scenario;
use std::collections::HashSet;

fn listed(ui: &Ui) -> Vec<ThreadKey> {
    let rows = ui.main().mailbox.list.rows();
    rows.iter().map(|row| row.key.clone()).collect()
}

fn read_all(ui: &mut Ui, tx: &mut Tx) {
    while ui.main().mailbox.feed.has_more() {
        feed::read_next(ui);
        ui.settle(tx);
        assert!(ui.main().mailbox.feed.failure().is_none());
    }
}

#[test]
fn mail_that_comes_between_two_pages_neither_hides_nor_repeats_any() {
    let (mut whole, _fake) = started(Scenario::LongInbox);
    let tx = &mut Tx::default();
    read_all(&mut whole, tx);
    let expected = listed(&whole);

    let (mut ui, fake) = started(Scenario::LongInbox);
    let first_page = listed(&ui).len();
    assert!(first_page < expected.len(), "there is a second page");
    let account = ui.data.accounts.ids().remove(0);
    fake.receive_mail(&account, "new@sample.example", "New", "<p>New</p>");
    ui.settle(tx);
    read_all(&mut ui, tx);

    let found = listed(&ui);
    assert_eq!(found.len(), expected.len() + 1);
    let unique: HashSet<&ThreadKey> = found.iter().collect();
    assert_eq!(unique.len(), found.len());
    assert!(expected.iter().all(|key| unique.contains(key)));
}

#[test]
fn a_ticked_conversation_is_the_only_one_with_its_id_that_is_acted_on() {
    let (mut ui, _fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let all = listed(&ui);
    let one = all[0].clone();
    let twin = all
        .iter()
        .find(|key| key.thread_id == one.thread_id && key.account_id != one.account_id)
        .expect("the ids collide")
        .clone();

    selection::toggle(&mut ui, &one);
    commands::run(&mut ui, Command::MailboxTrashThread, tx);
    ui.settle(tx);

    let left = listed(&ui);
    assert!(!left.contains(&one));
    assert!(left.contains(&twin));
    assert_eq!(left.len(), all.len() - 1);
}

#[test]
fn what_is_no_longer_listed_is_no_longer_ticked() {
    let (mut ui, _fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let keys = listed(&ui);
    selection::toggle(&mut ui, &keys[0]);
    selection::toggle(&mut ui, &keys[1]);

    // The engine says that it went, from another device.
    threads_changed(&mut ui, &[ThreadListChange::Remove(keys[0].clone())], tx);
    assert_eq!(ui.main().mailbox.checked, [keys[1].clone()]);

    // A bulk action on another account's list must not reach the rows ticked in this one.
    let target = Target {
        account_id: Some(keys[1].account_id.clone()),
        place: nav::INBOX,
    };
    nav::open(&mut ui, target, tx);
    ui.settle(tx);
    assert!(ui.main().mailbox.checked.is_empty());
}
