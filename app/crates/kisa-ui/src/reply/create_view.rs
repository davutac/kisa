//! The button that lets AI write the reply, and the panel that asks what it should say.

use super::create::{self, Create};
use crate::compose::ai_button::tip;
use crate::compose::letter::Work;
use crate::hotkeys::Command;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_kit::Look;
use kisa_kit::icons::lucide::MESSAGE_SQUARE_PLUS;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::input::Input;
use kisa_kit::ui::popover::{Popover, popover_description, popover_title};
use rune::{Align, El, Key, Side, Tx, col};

const KEY: &str = "reply-create";
const TRIGGER: &str = "reply-create-trigger";
/// What the engine takes.
const MAX_INSTRUCTIONS: usize = 4000;

fn state(ui: &mut Ui, win: WindowId) -> &mut Create {
    &mut ui.reader_mut(win).reply.create
}

pub(super) fn button(ui: &Ui, win: WindowId, look: Look, layer: &mut Vec<El>) -> El {
    let Some(reply) = ui.reader(win).map(|reader| &reader.reply) else {
        return col();
    };
    let command = Command::ThreadComposerCreateReply;
    let can_create = create::can_create(ui, win);
    let is_working = reply.letter.work == Some(Work::Creating);
    let corner = Size::Default.radius();
    let mut trigger = Button::new(KEY)
        .name(command.label())
        .variant(Variant::Ghost)
        .corners([corner, 0.0, 0.0, corner])
        .label(if is_working {
            "Creating…"
        } else {
            "Create reply"
        })
        .disabled(!can_create)
        .focusable_when_disabled();
    trigger = if is_working {
        trigger.start(spinner(look, 14.0).color(look.theme.foreground))
    } else {
        trigger.icon(&MESSAGE_SQUARE_PLUS)
    };
    let is_open = reply.create.is_open && can_create;
    let trigger = Popover::new(KEY, "Create reply")
        .side(Side::Top)
        .align(Align::Start)
        .width(Some(320.0))
        .gap(8.0)
        .child(
            col()
                .items_stretch()
                .gap(4.0)
                .child(popover_title(look, "Create reply"))
                .child(popover_description(
                    look,
                    "Tell Kisa what the reply should say, or leave this blank to use the \
                     conversation context.",
                )),
        )
        .child(instructions(&reply.create, win, look))
        .child(
            Button::new("reply-create-go")
                .label("Create")
                .size(Size::Sm)
                .grow()
                .on_press(move |ui: &mut Ui, _: &mut Tx| create::create(ui, win))
                .build(look),
        )
        .build(
            look,
            trigger,
            is_open,
            move |ui: &mut Ui| &mut state(ui, win).is_open,
            layer,
        );
    if is_open {
        return trigger;
    }
    tip(ui, look, command, TRIGGER, layer, trigger)
}

fn instructions(create: &Create, win: WindowId, look: Look) -> El {
    Input::new("reply-instructions", &create.instructions)
        .name("Reply instructions")
        .spellcheck()
        .placeholder("For example: Say Tuesday works and ask what time suits them.")
        .area()
        .min_height(96.0)
        .max_height(268.0)
        .autofocus()
        .on_edit(move |ui: &mut Ui| &mut state(ui, win).instructions)
        .on_key(move |ui: &mut Ui, event, _| {
            let goes = event.key == Key::Enter && (event.mods.cmd || event.mods.ctrl);
            if goes {
                create::create(ui, win);
            }
            goes
        })
        .build(look)
        .max_len(MAX_INSTRUCTIONS)
}
