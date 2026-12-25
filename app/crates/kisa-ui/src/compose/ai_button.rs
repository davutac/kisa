//! The AI buttons of an editor, whose tooltip names the model that would work.

use super::ai_model;
use super::letter::{Message, Place, letter};
use super::{clean, create, create_panel, toolbar};
use crate::hotkeys::Command;
use crate::shell::tip::Tip;
use crate::ui::Ui;
use kisa_contracts::DraftKind;
use kisa_kit::Look;
use kisa_kit::icons::lucide::SPARKLES;
use kisa_kit::ui::ai::AiLight;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::button_group::ButtonGroup;
use rune::{Cx, El, Side, Tx};

/// Writing a message and cleaning one up, inside one edge. A forward is only cleaned up.
pub(crate) fn group(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    message: Message,
    layer: &mut Vec<El>,
) -> El {
    let is_short = toolbar::is_short(cx, message.into());
    let is_forward =
        letter(ui, message.into()).is_some_and(|letter| letter.kind() == DraftKind::Forward);
    let mut group = ButtonGroup::new().name(match message {
        Message::New => "AI email actions",
        Message::Reply(_) => "AI reply actions",
    });
    let can_work = clean::can_clean(ui, message) || create::can_ask(ui, message);
    let is_working = letter(ui, message.into()).is_some_and(|letter| letter.versions.is_running());
    // The panel has the light while it is open. Two would vie for the eye.
    if !create::is_asking(ui, message) {
        group = group.ai(match (is_working, can_work) {
            (true, _) => AiLight::Working,
            (false, true) => AiLight::Resting,
            (false, false) => AiLight::Off,
        });
    }
    if !is_forward {
        group = group.child(create_panel::button(ui, look, message, is_short, layer));
    }
    let clean = clean_button(ui, look, message, is_forward, is_short, layer);
    group.child(clean).build(look)
}

/// "Clean". It stays in the Tab order while it cannot run, so that its tooltip can say why.
fn clean_button(
    ui: &Ui,
    look: Look,
    message: Message,
    is_alone: bool,
    is_short: bool,
    layer: &mut Vec<El>,
) -> El {
    let command = match message {
        Message::New => Command::ComposerClean,
        Message::Reply(_) => Command::ThreadComposerClean,
    };
    // Both a new email and a conversation in another window can show at once, and a tooltip goes by
    // its button's key.
    let key = Place::from(message).key(&format!("clean-{:?}", message.win()));
    let corner = Size::Default.radius();
    let left = if is_alone { corner } else { 0.0 };
    let button = Button::new(key.clone());
    let button = if is_short {
        button
    } else {
        button.label("Clean")
    };
    let button = button
        .name(command.label())
        .variant(Variant::Ghost)
        .corners([left, corner, corner, left])
        .icon(&SPARKLES)
        .disabled(!clean::can_clean(ui, message))
        .focusable_when_disabled()
        .on_press(move |ui: &mut Ui, _: &mut Tx| clean::clean(ui, message))
        .build(look)
        // Its border lies over its neighbour's, as in a group of plain buttons.
        .ml(if is_alone { 0.0 } else { -1.0 });
    tip(ui, look, command, &key, layer, button)
}

/// The command and its keys, and the model under them.
pub(super) fn tip(
    ui: &Ui,
    look: Look,
    command: Command,
    key: &str,
    layer: &mut Vec<El>,
    button: El,
) -> El {
    Tip::new(Side::Top, command.label())
        .command(command)
        .details(vec![ai_model::label(&ui.data.ai)])
        .on(ui, look, layer, key, button)
}
