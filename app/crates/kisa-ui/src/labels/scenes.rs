//! This module's scenes; see `crate::scenes`.

use super::{CONVERSATION_PICKER, Request, categorize, open_dialog, open_picker};
use crate::mailbox::{self, Where};
use crate::scenes::{Scene, find_thread};
use crate::windows::MAIN;
use kisa_fake::Scenario;

/// The capture is `labels-menu`. The label dialog has none; its look is in the specification.
pub(crate) const SCENES: &[Scene] = &[
    Scene::new("labels-menu", |ui, tx| {
        let key = find_thread(ui, "Rebrand: round two feedback");
        mailbox::open(ui, key.clone(), Where::Inline, tx);
        ui.settle(tx);
        open_picker(ui, MAIN, vec![key], CONVERSATION_PICKER, tx);
    }),
    Scene::new("labels-categorizing", |ui, tx| {
        let key = find_thread(ui, "Rebrand: round two feedback");
        mailbox::open(ui, key.clone(), Where::Inline, tx);
        ui.settle(tx);
        categorize::categorize(ui, MAIN, key);
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| fake.hold(kisa_fake::Method::CategorizeThread)),
    Scene::new("label-new", |ui, tx| {
        let Some(account_id) = ui.data.accounts.ids().into_iter().next() else {
            return;
        };
        let request = Request {
            account_id,
            label: None,
            on_saved: None,
        };
        open_dialog(ui, MAIN, request, tx);
    }),
];
