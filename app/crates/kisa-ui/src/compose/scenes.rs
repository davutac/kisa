//! This module's scenes; see `crate::scenes`.

use super::letter::{Message, Place, draft, letter_mut, signature_for};
use super::{clean, create, files, people, schedule, send, stash};
use crate::hotkeys::Command;
use crate::nav::{self, Page};
use crate::scenes::Scene;
use crate::scheduled as scheduled_list;
use crate::ui::Ui;
use kisa_contracts::{
    Draft, DraftAttachment, DraftKind, EmailSignature, ReferenceId, StructuredSignature,
    WritingStyleId,
};
use kisa_fake::Scenario;
use kisa_kit::ui::input::put_text;
use people::Field;
use rune::Tx;

const PRICES: &str = "Prices are one size larger now.";

/// The captures are `compose`, `compose-suggestions`, `compose-filled`, `compose-ready`,
/// `schedule-picker`, `schedule-custom`, `schedule-toast`, `scheduled-open`, `send-toast` and
/// `stash-list`.
pub(crate) const SCENES: &[Scene] = &[
    Scene::new("compose", show),
    Scene::new("compose-suggestions", |ui, tx| {
        show(ui, tx);
        type_name(ui, tx);
    }),
    Scene::new("compose-filled", |ui, tx| {
        show(ui, tx);
        fill_loosely(ui, tx);
    }),
    Scene::new("compose-ready", ready),
    Scene::new("compose-create", jot_down).scenario(Scenario::Populated),
    Scene::new("compose-creating", |ui, tx| {
        jot_down(ui, tx);
        create::create(ui, Message::New);
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| fake.hold(kisa_fake::Method::GenerateEmail)),
    Scene::new("compose-created", |ui, tx| {
        jot_down(ui, tx);
        create::create(ui, Message::New);
        ui.settle(tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("compose-cleaning", |ui, tx| {
        ready(ui, tx);
        clean::clean(ui, Message::New);
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| fake.hold(kisa_fake::Method::CleanupEmailDraft)),
    Scene::new("compose-styles", |ui, tx| {
        jot_down(ui, tx);
        create::create(ui, Message::New);
        ui.settle(tx);
        let letter = letter_mut(ui, Place::New);
        letter.edit_body(|doc| doc.replace_content(&format!("<p>{PRICES}</p>")));
        create::toggle(ui, Message::New, tx);
        letter_mut(ui, Place::New).create.style = style("direct");
        create::create(ui, Message::New);
        ui.settle(tx);
        create::toggle(ui, Message::New, tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("compose-notes", |ui, tx| {
        jot_down(ui, tx);
        super::close(ui, tx);
    })
    .scenario(Scenario::Populated),
    Scene::new("compose-create-failed", |ui, tx| {
        jot_down(ui, tx);
        create::create(ui, Message::New);
        ui.settle(tx);
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| {
        fake.fail_next(
            kisa_fake::Method::GenerateEmail,
            "Could not write the email",
        );
    }),
    Scene::new("schedule-picker", |ui, tx| {
        ready(ui, tx);
        ui.main_mut().compose.delivery.menu.open();
    }),
    Scene::new("schedule-custom", |ui, tx| {
        ready(ui, tx);
        schedule::open_custom(ui, tx);
    }),
    Scene::new("schedule-picked", |ui, tx| {
        ready(ui, tx);
        let at = ui.clock.now() + 3 * 60 * 60 * 1000;
        schedule::pick(ui, at, tx);
    }),
    Scene::new("stash-list", |ui, tx| {
        ready(ui, tx);
        put_aside(ui);
        stash::open_picker(ui, tx);
    }),
    Scene::new("schedule-toast", scheduled),
    Scene::new("scheduled-open", |ui, tx| {
        scheduled(ui, tx);
        nav::toggle_page(ui, Page::Scheduled, tx);
        ui.settle(tx);
        scheduled_list::run(ui, Command::ScheduledNext, tx);
        scheduled_list::run(ui, Command::ScheduledOpen, tx);
        ui.settle(tx);
    }),
    Scene::new("send-toast", |ui, tx| {
        scheduled(ui, tx);
        nav::toggle_page(ui, Page::Scheduled, tx);
        ui.settle(tx);
        ready(ui, tx);
        letter_mut(ui, Place::New).put_subject("Cup sleeves");
        send::deliver(ui, tx);
    }),
    Scene::new("compose-dropping", |ui, tx| {
        ready(ui, tx);
        ui.main_mut().compose.letter.is_dropped_on = true;
    }),
    Scene::new("compose-everything", everything).scenario(Scenario::Populated),
    Scene::new("compose-signature", |ui, tx| {
        ready(ui, tx);
        sign(ui);
    }),
    Scene::new("compose-unsigned", |ui, tx| {
        ready(ui, tx);
        sign(ui);
        super::signature::remove(ui, Message::New, tx);
    }),
    Scene::new("compose-discard", |ui, tx| {
        ready(ui, tx);
        super::discard(ui, tx);
    }),
];

fn show(ui: &mut Ui, tx: &mut Tx) {
    nav::toggle_page(ui, Page::Compose, tx);
    ui.settle(tx);
}

fn style(id: &str) -> Option<WritingStyleId> {
    WritingStyleId::new(id).ok()
}

/// Notes for AI in the panel, in a style.
fn jot_down(ui: &mut Ui, tx: &mut Tx) {
    show(ui, tx);
    create::toggle(ui, Message::New, tx);
    create::jot_down(
        ui,
        Message::New,
        "jonas boards are done, prices bigger like he wanted, meet tuesday? no wait tuesday morning",
        style("friendly"),
    );
}

fn scheduled(ui: &mut Ui, tx: &mut Tx) {
    ready(ui, tx);
    let preset = kisa_shared::schedule::SchedulePreset::ALL[0];
    let at = preset.scheduled_at(ui.clock.now(), ui.clock.dates().time_zone());
    schedule::schedule(ui, at, tx);
    ui.settle(tx);
}

fn type_name(ui: &mut Ui, tx: &mut Tx) {
    put_text(&mut letter_mut(ui, Place::New).to.typing.query, "jon");
    people::typed(ui, Place::New, Field::To);
    ui.settle(tx);
}

/// Without a sender, and with a name that is no address.
fn fill_loosely(ui: &mut Ui, tx: &mut Tx) {
    type_name(ui, tx);
    let letter = letter_mut(ui, Place::New);
    letter.put_subject("Menu boards, round three");
    letter.edit_body(|doc| {
        doc.replace_content("<p>Hi Jonas, prices are one size larger now.</p>");
    });
    people::commit(ui, Place::New, Field::To, tx);
    tx.focus(Place::New.body_key(), false);
}

/// An email that can be sent, over one that was stashed before.
fn ready(ui: &mut Ui, tx: &mut Tx) {
    show(ui, tx);
    fill_loosely(ui, tx);
    letter_mut(ui, Place::New).to.clear();
    put_aside(ui);
    if let Some(sender) = ui.data.accounts.ids().into_iter().next() {
        super::select_account(ui, sender);
    }
    let letter = letter_mut(ui, Place::New);
    letter.to.addresses = vec!["jonas@harborcoffee.example".to_owned()];
    letter.put_subject("Menu boards, round three");
    letter.edit_body(|doc| doc.replace_content(&format!("<p>{PRICES}</p>")));
    tx.focus(Place::New.body_key(), false);
}

/// As `stash::stash`, without the toast, which has gone in the captures.
fn put_aside(ui: &mut Ui) {
    let is_first = stash::available(ui).next().is_none();
    let now = ui.clock.now() + if is_first { 0 } else { 2 * 60_000 };
    if let Some(input) = draft(ui, Message::New) {
        ui.main_mut().compose.stash.put(Draft {
            input,
            created_at: now,
            updated_at: now,
        });
    }
    let blank = super::blank_letter(ui, None);
    super::put_letter(ui, blank);
}

/// Files and a draft that was cleaned up.
fn everything(ui: &mut Ui, tx: &mut Tx) {
    ready(ui, tx);
    let file = |name: &str, size| DraftAttachment {
        content_id: None,
        filename: name.to_owned(),
        id: name.to_owned(),
        media_type: "application/pdf".to_owned(),
        reference_id: ReferenceId::new(name).expect("it has a name"),
        size,
    };
    letter_mut(ui, Place::New).files = files::Files::of(vec![
        file("Menu boards.pdf", 482_113),
        file(
            "Prices for the winter season, all three shops, second draft.xlsx",
            2_840_000,
        ),
    ]);
    super::clean::clean(ui, Message::New);
    ui.settle(tx);
}

fn sign(ui: &mut Ui) {
    let Some(account_id) = ui.data.accounts.ids().into_iter().next() else {
        return;
    };
    let mut settings = ui.data.account_settings.of(&account_id);
    settings.email_signature = EmailSignature::Structured(StructuredSignature {
        company: "Fernhill Studio".to_owned(),
        company_url: Some("https://fernhill.example".to_owned()),
        name: "Maya Lindqvist".to_owned(),
        role: "Designer".to_owned(),
        ..StructuredSignature::default()
    });
    letter_mut(ui, Place::New).signature =
        signature_for(&account_id, &settings.email_signature, DraftKind::New);
    crate::data::account_settings::changed(ui, Ok(vec![settings]));
}
