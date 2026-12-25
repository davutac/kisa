//! This module's scenes; see `crate::scenes`.
//!
//! `account-expanded`, `labels-expanded`, `sidebar-hidden` and `tooltip-new-email` are captures. The
//! sidebar of `starred`, `label-place`, `unread-filter`, `scheduled-list` and `templates-empty` is in
//! the `sidebar-…` scenes here, whatever their pages show.

use super::style_notice::{self, Learned, Notice};
use super::{accounts, buttons::SHOW_SIDEBAR, toggle_sidebar};
use crate::hotkeys;
use crate::nav::{self, Page, Target};
use crate::prefs::{FavoriteLabel, MIN_SIDEBAR_WIDTH};
use crate::scenes::Scene;
use crate::ui::Ui;
use kisa_contracts::{AccountId, IndexProgress, IndexStatus, Mailbox, MailboxPlace, UpdateStatus};
use kisa_fake::{FakeKisaService, REFERENCE_NOW, Scenario};
use rune::{Mods, Tx};

const VERSION: &str = "0.3.0";

pub(crate) const SCENES: &[Scene] = &[
    Scene::new("account-expanded", open_first_account),
    Scene::new("labels-expanded", open_labels),
    Scene::new("sidebar-hidden", |ui, tx| {
        open_labels(ui, tx);
        toggle_sidebar(ui, tx);
        ui.main_mut().shell.tips.show_for_scene(SHOW_SIDEBAR);
    }),
    Scene::new("tooltip-new-email", |ui, _| {
        ui.main_mut().shell.tips.show_for_scene("sidebar-new-email");
    }),
    Scene::new("sidebar-starred", |ui, tx| {
        open_labels(ui, tx);
        open(ui, MailboxPlace::System(Mailbox::Starred), tx);
        let row = format!("Starred-{}", first(ui));
        ui.main_mut().shell.tips.show_for_scene(&row);
    }),
    Scene::new("sidebar-label", |ui, tx| {
        open_labels(ui, tx);
        open(ui, MailboxPlace::Label("Hiring".to_owned()), tx);
    }),
    Scene::new("sidebar-label-nested", |ui, tx| {
        open_labels(ui, tx);
        open(
            ui,
            MailboxPlace::Label("Clients/Harbor Coffee".to_owned()),
            tx,
        );
        let account = first(ui);
        ui.prefs.set_labels_expanded(&account, false);
    }),
    Scene::new("sidebar-unread", |ui, tx| {
        nav::set_unread_only(ui, true, tx);
    }),
    Scene::new("sidebar-scheduled", |ui, tx| {
        open_labels(ui, tx);
        nav::toggle_page(ui, Page::Scheduled, tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("sidebar-templates", |ui, tx| {
        open_labels(ui, tx);
        nav::toggle_page(ui, Page::Templates, tx);
    }),
    Scene::new("sidebar-compose", |ui, tx| {
        nav::toggle_page(ui, Page::Compose, tx);
    }),
    Scene::new("favorites", |ui, tx| {
        open_labels(ui, tx);
        let account_id = first(ui);
        let other = ui.data.accounts.ids()[1].clone();
        for (account_id, label) in [
            (&account_id, "Clients"),
            (&account_id, "Clients/Harbor Coffee"),
            (&other, "Clients"),
        ] {
            ui.prefs.toggle_favorite_label(FavoriteLabel {
                account_id: account_id.clone(),
                label: label.to_owned(),
            });
        }
        open(ui, MailboxPlace::Label("Clients".to_owned()), tx);
    }),
    Scene::new("hints", |ui, tx| {
        open_labels(ui, tx);
        let held = Mods {
            cmd: true,
            ..Mods::default()
        };
        hotkeys::on_mods(ui, held, tx);
    }),
    Scene::new("account-states", |_, _| {}).prepare(account_states),
    Scene::new("indexing-tooltip", |ui, _| {
        ui.main_mut().shell.tips.show_for_scene("index-progress");
    })
    .prepare(account_states),
    Scene::new("indexing-unknown", |_, _| {}).prepare(|fake| {
        fake.set_index_progress(IndexProgress {
            estimated_messages: None,
            oldest_indexed_at: None,
            ..progress("maya@fernhill.example", 40)
        });
    }),
    Scene::new("update-idle", |_, _| {}).prepare(|fake| fake.set_update_status(UpdateStatus::Idle)),
    Scene::new("update-checking", |_, _| {})
        .prepare(|fake| fake.set_update_status(UpdateStatus::Checking)),
    Scene::new("update-available", |ui, _| {
        ui.main_mut().shell.tips.show_for_scene("update");
    })
    .prepare(|fake| {
        fake.set_update_status(UpdateStatus::Available {
            version: VERSION.to_owned(),
        });
    }),
    Scene::new("update-downloading", |_, _| {})
        .prepare(|fake| fake.set_update_status(UpdateStatus::downloading(42.0, VERSION))),
    Scene::new("update-ready", |_, _| {}).prepare(|fake| {
        fake.set_update_status(UpdateStatus::Ready {
            version: VERSION.to_owned(),
        });
    }),
    Scene::new("styles-offer", offer).scenario(Scenario::Populated),
    Scene::new("styles-learning", learning),
    Scene::new("styles-learned", learned),
    Scene::new("styles-failed", failed),
    Scene::new("styles-offer-narrow", |ui, tx| {
        narrow(ui);
        offer(ui, tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("styles-learning-narrow", |ui, tx| {
        narrow(ui);
        learning(ui, tx);
    }),
    Scene::new("styles-learned-narrow", |ui, tx| {
        narrow(ui);
        learned(ui, tx);
    }),
    Scene::new("styles-failed-narrow", |ui, tx| {
        narrow(ui);
        failed(ui, tx);
    }),
];

fn narrow(ui: &mut Ui) {
    ui.prefs.set_sidebar_width(MIN_SIDEBAR_WIDTH);
}

fn offer(ui: &mut Ui, _: &mut Tx) {
    style_notice::show_for_scene(ui, Notice::Offer);
}

fn learning(ui: &mut Ui, _: &mut Tx) {
    style_notice::show_for_scene(ui, Notice::Learning);
}

fn learned(ui: &mut Ui, _: &mut Tx) {
    let names = ["Professional", "Friendly", "Casual", "Direct"].map(str::to_owned);
    let learned = Learned::Rewritten(names.to_vec());
    style_notice::show_for_scene(ui, Notice::Learned(learned));
}

fn failed(ui: &mut Ui, _: &mut Tx) {
    let error = "Too few of your sent emails fit these styles, so they stay as they are";
    style_notice::show_for_scene(ui, Notice::Failed(error.to_owned()));
}

fn first(ui: &Ui) -> AccountId {
    ui.data.accounts.all()[0].account_id.clone()
}

fn open_first_account(ui: &mut Ui, tx: &mut Tx) {
    accounts::select(ui, &first(ui), tx);
    ui.settle(tx);
}

fn open_labels(ui: &mut Ui, tx: &mut Tx) {
    open_first_account(ui, tx);
    ui.prefs.set_labels_expanded(&first(ui), true);
}

fn open(ui: &mut Ui, place: MailboxPlace, tx: &mut Tx) {
    let target = Target {
        account_id: Some(first(ui)),
        place,
    };
    nav::open(ui, target, tx);
    ui.settle(tx);
}

/// One account of each: syncing, indexing, and refused by its server.
pub(crate) fn account_states(fake: &FakeKisaService) {
    fake.set_syncing(vec![account("maya@fernhill.example")]);
    fake.set_index_progress(progress("maya.lindqvist@gmail.example", 12_840));
    fake.set_index_progress(progress("maya.lindqvist@icloud.example", 2100));
    fake.refuse_sign_in(&account("maya.lindqvist@outlook.example"));
}

fn progress(address: &str, indexed_messages: u64) -> IndexProgress {
    IndexProgress {
        account_id: account(address),
        error: None,
        estimated_messages: Some(18_300),
        estimated_threads: Some(9000),
        indexed_messages,
        indexed_threads: indexed_messages / 2,
        oldest_indexed_at: Some(REFERENCE_NOW - 400 * 24 * 60 * 60 * 1000),
        status: IndexStatus::Running,
    }
}

fn account(address: &str) -> AccountId {
    AccountId::new(address).expect("an address")
}
