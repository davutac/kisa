//! The AI buttons of an editor, whose tooltip names the model that would work.

use super::ai_model;
use super::clean;
use super::letter::{Message, Place};
use crate::hotkeys::Command;
use crate::shell::tip::Tip;
use crate::ui::Ui;
use kisa_kit::Look;
use kisa_kit::icons::lucide::SPARKLES;
use kisa_kit::ui::button::{Button, Variant};
use rune::{El, Side, Tx};

/// "Clean". It stays in the Tab order while it cannot run, so that its tooltip can say why.
pub(crate) fn clean_button(ui: &Ui, message: Message) -> Button {
    let command = clean_command(message);
    Button::new(clean_key(message))
        .label("Clean")
        .name(command.label())
        .variant(Variant::Ai)
        .icon(&SPARKLES)
        .disabled(!clean::can_clean(ui, message))
        .focusable_when_disabled()
        .on_press(move |ui: &mut Ui, _: &mut Tx| clean::clean(ui, message))
}

/// Both a new email and a conversation in another window can show at once, and a tooltip goes by its
/// button's key.
fn clean_key(message: Message) -> String {
    let place = Place::from(message);
    place.key(&format!("clean-{:?}", message.win()))
}

fn clean_command(message: Message) -> Command {
    match message {
        Message::New => Command::ComposerClean,
        Message::Reply(_) => Command::ThreadComposerClean,
    }
}

pub(crate) fn clean_tip(
    ui: &Ui,
    look: Look,
    message: Message,
    layer: &mut Vec<El>,
    button: El,
) -> El {
    tip(
        ui,
        look,
        clean_command(message),
        &clean_key(message),
        layer,
        button,
    )
}

/// The command and its keys, and the model under them.
pub(crate) fn tip(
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
