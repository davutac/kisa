//! The button that lets AI write the text, and the panel over the toolbar that asks what it should say
//! and how.

use super::actions::{key_shade, send_keys};
use super::ai_button::tip;
use super::create::{self, Create};
use super::letter::{Message, Place, letter, letter_mut};
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use kisa_contracts::{MAX_AI_OPERATION_INSTRUCTIONS_LENGTH, WritingStyleId};
use kisa_kit::icons::lucide::{MESSAGE_SQUARE_PLUS, SPARKLES, SQUARE_PEN, X};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::ai::{AiLight, AiShape, ai_light};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::input::Input;
use kisa_kit::ui::toggle::{Toggle, toggle_group};
use kisa_kit::{Look, font};
use rune::{El, Key, LiveRegion, Tx, col, row, text};

/// The field grows with the notes, from two lines to about eight.
const LEAST: f32 = 44.0;
const MOST: f32 = 176.0;

const fn command(message: Message) -> Command {
    match message {
        Message::New => Command::ComposerCreateEmail,
        Message::Reply(_) => Command::ThreadComposerCreateReply,
    }
}

/// `is_short` leaves its words to the tooltip.
pub(super) fn button(
    ui: &Ui,
    look: Look,
    message: Message,
    is_short: bool,
    layer: &mut Vec<El>,
) -> El {
    let command = command(message);
    let (label, icon) = match message {
        Message::New => ("Create email", &SQUARE_PEN),
        Message::Reply(_) => ("Create reply", &MESSAGE_SQUARE_PLUS),
    };
    // Both a new email and a conversation in another window can show at once.
    let key = Place::from(message).key(&format!("create-{:?}", message.win()));
    let corner = Size::Default.radius();
    let is_open = create::is_asking(ui, message);
    let button = Button::new(key.clone());
    let button = if is_short {
        button
    } else {
        button.label(label)
    };
    let button = button
        .name(command.label())
        .variant(if is_open {
            Variant::Secondary
        } else {
            Variant::Ghost
        })
        .corners([corner, 0.0, 0.0, corner])
        .icon(icon)
        .expanded(is_open)
        .disabled(!create::can_ask(ui, message))
        .focusable_when_disabled()
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            hotkeys::run(ui, message.win(), command, tx);
        })
        .build(look);
    tip(ui, look, command, &key, layer, button)
}

/// `None` while it is closed.
pub(super) fn panel(ui: &Ui, look: Look, message: Message) -> Option<El> {
    if !create::is_asking(ui, message) {
        return None;
    }
    let place = Place::from(message);
    let create = &letter(ui, place)?.create;
    let is_creating = create::is_creating(ui, message);
    let light = if is_creating {
        AiLight::Working
    } else {
        AiLight::Resting
    };
    let close = Button::icon_only(place.key("create-close"), "Close", &X)
        .size(Size::IconXs)
        .ink(look.theme.muted_foreground)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| create::close(ui, message, tx))
        .build(look)
        .help("Close");
    let field = row()
        .items_start()
        .gap(8.0)
        .child(notes(create, look, message))
        .child(close);
    let choices = row()
        .flex_wrap()
        .items_center()
        .gap(8.0)
        .children(styles(ui, create, look, message, is_creating))
        .child(go(ui, look, message));
    Some(
        col()
            .key(create::panel_key(message))
            .role("group")
            .label(command(message).label())
            .items_stretch()
            .gap(8.0)
            // The notes start where the text of the message does.
            .pl(16.0)
            .pr(8.0)
            .py(8.0)
            .child(ai_light(look, AiShape::Part, light))
            .child(field)
            .children(error(create, look))
            .child(choices),
    )
}

fn notes(create: &Create, look: Look, message: Message) -> El {
    let (name, placeholder) = match message {
        Message::New => (
            "Email notes",
            "What do you want to say? Rough notes in any order are enough.",
        ),
        Message::Reply(_) => (
            "Reply instructions",
            "What should the reply say? Leave this blank to answer from the conversation.",
        ),
    };
    Input::new(create::notes_key(message), &create.notes)
        .name(name)
        .spellcheck()
        .placeholder(placeholder)
        .area()
        .font(font::SM)
        .on_edit(move |ui: &mut Ui| &mut letter_mut(ui, message.into()).create.notes)
        // Whatever keys send, these write.
        .on_key(move |ui: &mut Ui, event, _| {
            let goes = event.key == Key::Enter && (event.mods.cmd || event.mods.ctrl);
            if goes {
                create::create(ui, message);
            }
            goes
        })
        .bare(look)
        .max_len(MAX_AI_OPERATION_INSTRUCTIONS_LENGTH)
        .min_h(LEAST)
        .max_h(MOST)
        .py(2.0)
}

/// Beside the button to try again with, where a toast would cover that.
fn error(create: &Create, look: Look) -> Option<El> {
    let error = create.error.clone()?;
    Some(
        text(error)
            .font(font::SM)
            .color(look.theme.destructive)
            .role("alert"),
    )
}

/// One of them is always chosen, "Auto" at first. They rest while AI writes in the chosen one. `None`
/// when the user has deleted them all.
fn styles(ui: &Ui, create: &Create, look: Look, message: Message, is_creating: bool) -> Option<El> {
    let styles = ui.data.writing_styles.all();
    if styles.is_empty() {
        return None;
    }
    let chosen = create::chosen_style(ui, create).map(|style| &style.id);
    let named = styles.iter().map(|it| (Some(&it.id), it.name.as_str()));
    let choices = std::iter::once((None, create::AUTO))
        .chain(named)
        .map(|(id, name)| {
            let is_chosen = chosen == id;
            let ink = if is_chosen {
                look.theme.foreground
            } else {
                look.theme.muted_foreground
            };
            // An id may be any word.
            let key = id.map_or("style-auto".to_owned(), |id| format!("style-of-{id}"));
            let id: Option<WritingStyleId> = id.cloned();
            Toggle::new(Place::from(message).key(&key), name.to_owned(), is_chosen)
                .size(Size::Sm)
                .face(|face| face.label(name.to_owned()).ink(ink))
                .disabled(is_creating)
                .focusable_when_disabled()
                .on_toggle(move |ui: &mut Ui, _| {
                    letter_mut(ui, message.into()).create.style.clone_from(&id);
                })
                .build(look)
        });
    Some(
        toggle_group("Writing style")
            .flex_wrap()
            .gap(2.0)
            // Their words line up with the notes.
            .ml(-8.0)
            .children(choices),
    )
}

/// "Create", or what AI is doing and the way to stop it. Stop is not where "Create" was, so that a second
/// click there stops nothing.
fn go(ui: &Ui, look: Look, message: Message) -> El {
    let place = Place::from(message);
    let end = row().grow(1.0).justify_end().items_center();
    if create::is_creating(ui, message) {
        let stop = Button::new(place.key("create-stop"))
            .label("Stop")
            .name("Stop writing")
            .variant(Variant::Ghost)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| create::stop(ui, message, tx))
            .build(look);
        let ink = look.theme.foreground;
        let status = row()
            .role("status")
            .live_region(LiveRegion::Polite)
            .items_center()
            .gap(6.0)
            .px(10.0)
            .child(spinner(look, 12.0).color(ink))
            .child(
                text("Writing…")
                    .font(font::medium(font::XS_RELAXED))
                    .color(ink),
            );
        return end.gap(4.0).child(stop).child(status);
    }
    let can_create = create::can_create(ui, message);
    let send = match message {
        Message::New => Command::ComposerSend,
        Message::Reply(_) => Command::ThreadComposerSend,
    };
    let button = Button::new(place.key("create-go"))
        .label("Create")
        .name("Create")
        .icon(&SPARKLES)
        .variant(if can_create {
            Variant::Default
        } else {
            Variant::Secondary
        })
        .disabled(!can_create)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            create::create(ui, message);
            // The button gives way to what AI is doing.
            tx.focus(create::notes_key(message), false);
        })
        .end(send_keys(ui, look, send).fill(key_shade(look, can_create)))
        .build(look);
    end.child(button)
}
