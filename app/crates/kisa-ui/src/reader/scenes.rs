//! This module's scenes; see `crate::scenes`. A picture holds no web view, so messages are blank in
//! them, and as high as WebKit makes them in the reference captures.

use super::bodies::{self, BodyId, Part};
use super::commands;
use crate::hotkeys::Command;
use crate::mailbox::{self, Where};
use crate::scenes::{Scene, find_thread, stand_in};
use crate::ui::Ui;
use crate::windows::{self, MAIN, WindowId};
use kisa_contracts::ReplyAction;
use kisa_fake::{Method, Scenario};
use rune::Tx;

pub(crate) const SCENES: &[Scene] = &[
    Scene::new("thread", rebrand),
    Scene::new("thread-bottom", |ui, tx| {
        rebrand(ui, tx);
        tx.scroll_to_y(super::view::SCROLLER, 10_000.0);
    }),
    Scene::new("thread-quote-open", quote_open),
    Scene::new("thread-expanded", quote_open),
    Scene::new("thread-all-expanded", |ui, tx| {
        rebrand(ui, tx);
        commands::run(ui, MAIN, Command::ThreadToggleAllMessages, tx);
        ui.settle(tx);
    }),
    Scene::new("thread-summary", |ui, tx| {
        rebrand(ui, tx);
        commands::run(ui, MAIN, Command::ThreadSummarize, tx);
        ui.settle(tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("thread-summarizing", |ui, tx| {
        rebrand(ui, tx);
        commands::run(ui, MAIN, Command::ThreadSummarize, tx);
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| fake.hold(Method::SummarizeThread)),
    Scene::new("newsletter", |ui, tx| {
        open(ui, "Type Notes", &[553.0], tx);
    }),
    Scene::new("receipt", |ui, tx| {
        open(ui, "Your order has shipped", &[472.0], tx);
    }),
    Scene::new("popout", |ui, tx| {
        let key = find_thread(ui, REBRAND);
        windows::open_conversation(ui, key, tx);
        stand_in(ui);
        let win = ui.windows.stand_in.unwrap_or(MAIN);
        ui.settle(tx);
        measured(ui, win, &REBRAND_HEIGHTS);
    }),
    Scene::new("thread-loading", |ui, tx| {
        let key = find_thread(ui, REBRAND);
        mailbox::open(ui, key, Where::Inline, tx);
    })
    .prepare(|fake| fake.hold(Method::LoadThread)),
    Scene::new("thread-failed", |ui, tx| {
        let key = find_thread(ui, REBRAND);
        mailbox::open(ui, key, Where::Inline, tx);
        ui.settle(tx);
    })
    .prepare(|fake| fake.fail_next(Method::LoadThread, kisa_contracts::fallback::LOAD_THREAD)),
];

const REBRAND: &str = "Rebrand: round two feedback";
const REBRAND_HEIGHTS: [f32; 4] = [223.0; 4];

pub(crate) fn rebrand(ui: &mut Ui, tx: &mut Tx) {
    open(ui, REBRAND, &REBRAND_HEIGHTS, tx);
}

fn quote_open(ui: &mut Ui, tx: &mut Tx) {
    rebrand(ui, tx);
    let Some(id) = commands::selected(ui, MAIN).map(|message| message.id.clone()) else {
        return;
    };
    bodies::toggle_quote(ui, MAIN, &id, 0, tx);
    let heights = &mut ui.reader_mut(MAIN).bodies.scene_heights;
    heights.insert(BodyId::new(&id, Part::Quote(0)), 130.0);
    commands::reply(ui, MAIN, ReplyAction::Reply, tx);
    ui.settle(tx);
}

fn open(ui: &mut Ui, subject: &str, heights: &[f32], tx: &mut Tx) {
    let key = find_thread(ui, subject);
    mailbox::open(ui, key, Where::Inline, tx);
    ui.settle(tx);
    measured(ui, MAIN, heights);
}

fn measured(ui: &mut Ui, win: WindowId, heights: &[f32]) {
    let reader = ui.reader_mut(win);
    let ids = reader.message_ids();
    for (id, height) in ids.iter().zip(heights) {
        let id = BodyId::new(id, Part::Own);
        reader.bodies.scene_heights.insert(id, *height);
    }
}
