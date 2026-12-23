//! This module's scenes; see `crate::scenes`.

use super::{Page, SCROLLER, account, close, data, open, state};
use crate::scenes::Scene;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::AccountId;
use rune::Tx;
use std::time::Duration;

pub(crate) const SCENES: &[Scene] = &[
    Scene::new("settings-general", |ui, tx| {
        open(ui, Some(Page::General), tx);
    }),
    Scene::new("settings-shortcuts", |ui, tx| {
        open(ui, Some(Page::Shortcuts), tx);
    }),
    Scene::new("settings-ai", |ui, tx| {
        open(ui, Some(Page::AiWriting), tx);
    }),
    Scene::new("settings-data", |ui, tx| {
        open(ui, Some(Page::Data), tx);
    }),
    Scene::new("settings-account", open_first_account),
    Scene::new("settings-account-end", |ui, tx| {
        open_first_account(ui, tx);
        scroll_to_end(tx);
    }),
    Scene::new("settings-search", |ui, tx| {
        open_first_account(ui, tx);
        scroll_to_end(tx);
        state(ui).view.search.query = rune::TextEdit::new("sign");
    }),
    Scene::new("confirm-disconnect", |ui, tx| {
        open_first_account(ui, tx);
        scroll_to_end(tx);
        if let Some(account_id) = first_account(ui) {
            account::disconnect::ask(ui, account_id);
        }
    }),
    // Opens after 100 milliseconds and closes after 500, for the two recordings.
    Scene::new("settings-close", |ui, _| {
        // A timer is no input, so it has to ask for the motion that a key or a click gets.
        ui.after(MAIN, Duration::from_millis(100), |ui, tx| {
            tx.animated();
            open(ui, None, tx);
        });
        ui.after(MAIN, Duration::from_millis(500), |ui, tx| {
            tx.animated();
            close(ui, tx);
        });
    }),
    // Without captures.
    Scene::new("settings-signature", |ui, tx| {
        open_first_account(ui, tx);
        account::signature::show(ui, false);
    }),
    Scene::new("settings-signature-freeform", |ui, tx| {
        open_first_account(ui, tx);
        account::signature::show(ui, true);
    }),
    Scene::new("settings-import", |ui, tx| {
        open(ui, Some(Page::Data), tx);
        data::import::open(ui);
    }),
];

fn first_account(ui: &Ui) -> Option<AccountId> {
    ui.data.accounts.ids().into_iter().next()
}

fn open_first_account(ui: &mut Ui, tx: &mut Tx) {
    let account_id = first_account(ui);
    open(ui, account_id.map(Page::Account), tx);
}

fn scroll_to_end(tx: &mut Tx) {
    tx.scroll_to_instant(SCROLLER, 0.0, 10_000.0);
}
