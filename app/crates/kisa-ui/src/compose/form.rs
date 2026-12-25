//! The form of a new email and of a scheduled one: From over the recipients, the subject and the
//! text.

use super::editor::{self, EditorWords};
use super::letter::{Message, Place, letter, letter_mut};
use super::{
    ai_button, create_panel, drop, fields, files, signature, toolbar, tray, version_strip,
};
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use kisa_kit::collapse::unfold;
use kisa_kit::icons::lucide::PAPERCLIP;
use kisa_kit::paint::radius;
use kisa_kit::ui::button::Button;
use kisa_kit::ui::input::Input;
use kisa_kit::{Look, font};
use rune::{Cx, El, ScrollSpec, Tx, col, row};

const PLACE: Place = Place::New;
/// As long as a line of a message's header may be.
const MAX_SUBJECT: usize = 998;

pub(super) fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let name = if ui.main().compose.scheduled.is_some() {
        "Scheduled email"
    } else {
        "New email"
    };
    let words = EditorWords {
        label: "Message",
        placeholder: "Write a message",
    };
    let ai = ai_button::group(ui, look, cx, Message::New, layer);
    let form = col()
        .key("compose-form")
        .role("form")
        .label(name)
        .scroll(ScrollSpec::default())
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_stretch()
        .child(fields::from_picker(ui, look, cx, PLACE, layer))
        .child(fields::recipients(ui, look, PLACE, layer))
        .child(subject(ui, look))
        .child(
            message(ui, look, cx, Message::New, &words, ai, layer)
                .min_h(160.0)
                .grow(1.0),
        );
    let card = col()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_stretch()
        .radius(radius::XL)
        .border(1.0, look.theme.border)
        .padding(1.0)
        .clip_rounded(radius::XL)
        .fill(look.theme.card)
        .child(form);
    let page = col()
        .role("region")
        .label(name)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_stretch()
        .fill(look.theme.background)
        .pt(4.0)
        .px(16.0)
        .pb(16.0)
        .child(card);
    drop::onto_form(ui, look, Message::New, page)
}

/// The text with all that goes with it, over the toolbar with the `ai` buttons in it.
pub(crate) fn message(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    message: Message,
    words: &EditorWords,
    ai: El,
    layer: &mut Vec<El>,
) -> El {
    let text = editor::message(ui, look, cx, message, words, layer);
    let end = vec![ai, attach(ui, look, message)];
    let tools = toolbar::view(ui, look, cx, message.into(), end, layer);
    let place = Place::from(message);
    let ended = |part: Option<El>| part.map(|part| editor::under(look, part));
    let come_and_go = [
        ("files-place", ended(tray::tray(ui, look, message))),
        (
            "history-place",
            ended(version_strip::strip(ui, look, message)),
        ),
        (
            "create-place",
            ended(create_panel::panel(ui, look, message)),
        ),
    ];
    let come_and_go = come_and_go.map(|(key, part)| unfold(look, place.key(key), part));
    let signature = ended(signature::block(ui, look, message));
    let parts = signature.into_iter().chain(come_and_go).collect();
    editor::stack(look, text, parts, tools)
}

fn attach(ui: &Ui, look: Look, message: Message) -> El {
    let command = match message {
        Message::New => Command::ComposerAttach,
        Message::Reply(_) => Command::ThreadComposerAttach,
    };
    let key = Place::from(message).key("attach");
    let button = Button::icon_only(key, command.label(), &PAPERCLIP)
        .disabled(!files::can_edit(ui, message))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| files::pick(ui, message, tx))
        .build(look);
    hotkeys::help(ui, button, command.label(), command, None)
}

fn subject(ui: &Ui, look: Look) -> El {
    let Some(letter) = letter(ui, PLACE) else {
        return row();
    };
    let input = Input::new(PLACE.key("subject"), &letter.subject)
        .name("Subject")
        .spellcheck()
        .placeholder("Subject")
        .font(font::tight(font::semibold(font::px(20.0, 27.5))))
        .disabled(letter.is_busy())
        .on_edit(|ui: &mut Ui| &mut letter_mut(ui, PLACE).subject)
        .on_change(|ui: &mut Ui, _| letter_mut(ui, PLACE).subject_changed())
        .bare(look)
        .max_len(MAX_SUBJECT);
    row()
        .items_center()
        .px(16.0)
        .pt(28.0)
        .pb(4.0)
        .child(input.grow(1.0).min_w(0.0))
}
