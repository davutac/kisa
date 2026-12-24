//! This module's scenes; see `crate::scenes`.

use super::actions;
use super::variables::{self, Target};
use crate::nav::{self, Page};
use crate::scenes::Scene;
use crate::ui::Ui;
use kisa_fake::Scenario;
use rune::Tx;

/// The captures are `templates-empty` and `templates-new`.
pub(crate) const SCENES: &[Scene] = &[
    Scene::new("templates-empty", show),
    Scene::new("templates-new", |ui, tx| {
        show(ui, tx);
        actions::create(ui, tx);
    }),
    Scene::new("templates-list", show).scenario(Scenario::Populated),
    Scene::new("templates-edit", edit).scenario(Scenario::Populated),
    Scene::new("templates-variables", |ui, tx| {
        edit(ui, tx);
        variables::open(ui, Target::Message);
    })
    .scenario(Scenario::Populated),
];

fn show(ui: &mut Ui, tx: &mut Tx) {
    nav::toggle_page(ui, Page::Templates, tx);
}

fn edit(ui: &mut Ui, tx: &mut Tx) {
    show(ui, tx);
    actions::step(ui, 1, tx);
}
