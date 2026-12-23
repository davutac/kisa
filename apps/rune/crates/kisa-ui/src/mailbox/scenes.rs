//! This module's scenes; see `crate::scenes`.

use super::{LIST, commands, feed, selection};
use crate::hotkeys::Command;
use crate::nav::{self, Target};
use crate::scenes::{Scene, find_thread};
use crate::ui::Ui;
use kisa_contracts::{Mailbox, MailboxPlace, UserError};
use kisa_fake::{Method, Scenario};
use rune::Tx;

pub(crate) const SCENES: &[Scene] = &[
    Scene::new("inbox", |_, _| {}),
    Scene::new("inbox-1280", |_, _| {}),
    Scene::new("inbox-again", nav::open_inbox),
    Scene::new("inbox-row-hover", |ui, _| {
        let row = find_thread(ui, "Rebrand: round two feedback");
        ui.main_mut().mailbox.hovered = Some(row);
    }),
    Scene::new("bulk-bar", |ui, _| {
        tick(ui, &["Contract for the spring campaign"]);
    }),
    Scene::new("bulk-bar-some", |ui, _| {
        tick(ui, &["Rebrand: round two feedback", "Dinner on Saturday?"]);
    }),
    Scene::new("labels-menu", |ui, tx| {
        tick(ui, &["Rebrand: round two feedback", "Dinner on Saturday?"]);
        commands::run(ui, Command::MailboxManageLabels, tx);
    }),
    Scene::new("starred", |ui, tx| show_of_first(ui, Mailbox::Starred, tx)),
    Scene::new("trash", |ui, tx| show_of_first(ui, Mailbox::Trash, tx)),
    Scene::new("spam", |ui, tx| show(ui, Mailbox::Spam, tx)),
    Scene::new("sent", |ui, tx| show(ui, Mailbox::Sent, tx)),
    Scene::new("label-place", |ui, tx| {
        go(ui, MailboxPlace::Label("Hiring".to_owned()), tx);
    }),
    Scene::new("unread-filter", |ui, tx| nav::set_unread_only(ui, true, tx)),
    Scene::new("mailbox-long", |ui, tx| {
        ui.main_mut().mailbox.scroll.jump(LIST, 4000.0, tx);
    })
    .scenario(Scenario::LongInbox),
    Scene::new("mailbox-focus", |ui, tx| {
        commands::run(ui, Command::MailboxNextThread, tx);
        commands::run(ui, Command::MailboxNextThread, tx);
        tx.focus(LIST, true);
    }),
    Scene::new("mailbox-loading", |_, _| {})
        .prepare(|fake| fake.hold(Method::ListCachedThreadPage)),
    Scene::new("mailbox-failed", |_, _| {}).prepare(|fake| {
        fake.fail_until_restored(
            Method::ListCachedThreadPage,
            UserError::new("Could not load mail"),
        );
    }),
    Scene::new("mailbox-page-failed", |ui, tx| {
        feed::fail_next_page(ui);
        ui.main_mut().mailbox.scroll.jump(LIST, 100_000.0, tx);
    })
    .scenario(Scenario::LongInbox),
    Scene::new("mailbox-empty", |ui, tx| {
        nav::set_unread_only(ui, true, tx);
        show_of_first(ui, Mailbox::Trash, tx);
    }),
];

fn show(ui: &mut Ui, mailbox: Mailbox, tx: &mut Tx) {
    go(ui, MailboxPlace::System(mailbox), tx);
}

/// The captures were taken with one account chosen.
fn show_of_first(ui: &mut Ui, mailbox: Mailbox, tx: &mut Tx) {
    let account_id = ui.data.accounts.ids().first().cloned();
    let place = MailboxPlace::System(mailbox);
    nav::open(ui, Target { account_id, place }, tx);
}

fn go(ui: &mut Ui, place: MailboxPlace, tx: &mut Tx) {
    let account_id = ui.main().nav.account().cloned();
    nav::open(ui, Target { account_id, place }, tx);
}

fn tick(ui: &mut Ui, subjects: &[&str]) {
    for subject in subjects {
        let key = find_thread(ui, subject);
        selection::toggle(ui, &key);
    }
}
