use crate::{Gallery, Page, section};
use kisa_kit::Look;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::confirm::{Confirms, Question};
use kisa_kit::ui::dialog::Dialog;
use kisa_kit::ui::field::Field;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::toast::{Toast, ToastKind, Toasts};
use rune::{TextEdit, Tx, col, row};
use std::time::Duration;

pub struct State {
    pub open: bool,
    pub confirms: Confirms<Gallery>,
    pub toasts: Toasts<Gallery>,
    /// Shown on the first poll: a scene has no `Tx` to show a toast with.
    pub waiting: Vec<fn() -> Toast<Gallery>>,
    name: TextEdit,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            confirms: Confirms::default(),
            toasts: Toasts::default(),
            waiting: Vec::new(),
            name: TextEdit::new("Receipts"),
        }
    }
}

pub fn sending() -> Toast<Gallery> {
    Toast::new(ToastKind::Default, "Sending email")
        .description("Offer for the flat")
        .action("Undo", |_: &mut Gallery, _| {})
        .countdown(Duration::from_secs(10))
}

pub fn archived() -> Toast<Gallery> {
    Toast::new(ToastKind::Success, "Thread archived").action("Undo", |_: &mut Gallery, _| {})
}

pub fn failed() -> Toast<Gallery> {
    Toast::new(ToastKind::Error, "Couldn't move the thread")
        .description("The server didn't answer. Try again in a moment.")
}

pub fn disconnect() -> Question<Gallery> {
    Question::new("Disconnect account?")
        .description("Kisa forgets the app password and deletes the mail it keeps on this Mac.")
        .subject("maya@example.com")
        .confirm_label("Disconnect")
        .destructive()
}

pub fn poll(gallery: &mut Gallery, tx: &mut Tx) -> bool {
    let waiting = std::mem::take(&mut gallery.dialogs.waiting);
    let some = !waiting.is_empty();
    for toast in waiting {
        gallery.dialogs.toasts.show(tx, toast());
    }
    Toasts::poll(gallery, |g: &mut Gallery| &mut g.dialogs.toasts, tx) || some
}

pub fn page(gallery: &Gallery, look: Look) -> Page {
    let state = &gallery.dialogs;
    let mut overlays = Vec::new();
    Dialog::new("rename", "Rename label")
        .description("The new name shows on every thread that has the label.")
        .child(
            Field::new(
                Input::new("rename-name", &state.name)
                    .name("Name")
                    .on_edit(|g: &mut Gallery| &mut g.dialogs.name)
                    .autofocus()
                    .build(look),
            )
            .label("Name")
            .build(look),
        )
        .footer([
            Button::new("rename-cancel")
                .label("Cancel")
                .variant(Variant::Secondary)
                .on_press(|g: &mut Gallery| g.dialogs.open = false)
                .build(look),
            Button::new("rename-save")
                .label("Save")
                .on_press(|g: &mut Gallery| g.dialogs.open = false)
                .build(look),
        ])
        .build(
            look,
            state.open,
            |g: &mut Gallery, _: &mut Tx| g.dialogs.open = false,
            &mut overlays,
        );
    state.confirms.build(
        look,
        |g: &mut Gallery| &mut g.dialogs.confirms,
        |g: &mut Gallery| &mut g.dialogs.toasts,
        &mut overlays,
    );
    state
        .toasts
        .build(look, |g: &mut Gallery| &mut g.dialogs.toasts, &mut overlays);

    let toast = |key: &'static str, label: &'static str, make: fn() -> Toast<Gallery>| {
        Button::new(key)
            .label(label)
            .variant(Variant::Secondary)
            .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                g.dialogs.toasts.show(tx, make());
            })
            .build(look)
    };
    let dialogs = row()
        .gap(8.0)
        .child(
            Button::new("open-dialog")
                .label("Rename label")
                .variant(Variant::Outline)
                .on_press(|g: &mut Gallery| g.dialogs.open = true)
                .build(look),
        )
        .child(
            Button::new("open-confirm")
                .label("Disconnect")
                .variant(Variant::Destructive)
                .on_press(|g: &mut Gallery| g.dialogs.confirms.ask(disconnect()))
                .build(look),
        );
    let toasts = row()
        .gap(8.0)
        .child(toast("toast-send", "Send", sending))
        .child(toast("toast-archive", "Archive", archived))
        .child(toast("toast-fail", "Fail", failed));
    let content = col()
        .gap(28.0)
        .child(section(look, "Dialogs", dialogs))
        .child(section(look, "Toasts", toasts));
    Page { content, overlays }
}
