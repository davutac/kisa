//! This module's scenes; see `crate::scenes`.

use super::{close, start};
use crate::compose::create;
use crate::compose::letter::{Message, Place, letter_mut};
use crate::reader::scenes::rebrand;
use crate::scenes::Scene;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::ReplyAction;
use kisa_fake::Scenario;
use rune::Tx;

/// The captures are `reply-open`, `reply-typed` and `after-discard`, taken before the answer.
pub(crate) const SCENES: &[Scene] = &[
    Scene::new("reply-open", |ui, tx| answer(ui, ReplyAction::Reply, tx)),
    Scene::new("reply-typed", typed),
    Scene::new("reply-forward", |ui, tx| {
        answer(ui, ReplyAction::Forward, tx);
    }),
    Scene::new("reply-create", |ui, tx| {
        answer(ui, ReplyAction::Reply, tx);
        create::toggle(ui, Message::Reply(MAIN), tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("reply-creating", |ui, tx| {
        answer(ui, ReplyAction::Reply, tx);
        create::toggle(ui, Message::Reply(MAIN), tx);
        create::create(ui, Message::Reply(MAIN));
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| fake.hold(kisa_fake::Method::GenerateEmailReply)),
    Scene::new("after-discard", |ui, tx| {
        typed(ui, tx);
        super::discard(ui, MAIN);
    }),
    Scene::new("reply-closed", |ui, tx| {
        typed(ui, tx);
        close(ui, MAIN, tx);
        ui.settle(tx);
    }),
];

fn answer(ui: &mut Ui, action: ReplyAction, tx: &mut Tx) {
    rebrand(ui, tx);
    super::opened(ui, MAIN);
    ui.settle(tx);
    let newest = ui
        .reader(MAIN)
        .and_then(|reader| reader.thread()?.messages.last());
    if let Some(id) = newest.map(|message| message.id.clone()) {
        start(ui, MAIN, id, action, tx);
    }
}

fn typed(ui: &mut Ui, tx: &mut Tx) {
    answer(ui, ReplyAction::Reply, tx);
    let letter = letter_mut(ui, Place::Reply(MAIN));
    letter.edit_body(|doc| {
        doc.replace_content("<p>Thanks, Jonas. I will send round three tomorrow.</p>");
    });
    super::changed(ui, MAIN, tx);
}
