//! Files that are dropped on a form or pasted into its text.

use super::editor;
use super::files::{self, Goal};
use super::letter::{Message, Place, letter, letter_mut};
use crate::ui::Ui;
use kisa_kit::icons;
use kisa_kit::icons::lucide::PAPERCLIP;
use kisa_kit::island::shown;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{ClipboardContent, El, Tx, row, text};
use std::path::PathBuf;

/// Files dropped anywhere on the form go beside the text. While they are over it, it says so.
pub(crate) fn onto_form(ui: &Ui, look: Look, message: Message, form: El) -> El {
    let place = Place::from(message);
    let can_edit = files::can_edit(ui, message);
    let is_over = letter(ui, place).is_some_and(|letter| letter.is_dropped_on) && can_edit;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let form = form.child(shown(overlay(look), is_over, curve));
    if !can_edit {
        return form;
    }
    form.on_drop_hover(move |ui: &mut Ui, is_over: bool, _: &mut Tx| {
        if letter(ui, place).is_some() {
            letter_mut(ui, place).is_dropped_on = is_over;
        }
    })
    .on_drop_files(move |ui: &mut Ui, paths: &[PathBuf], tx: &mut Tx| {
        if letter(ui, place).is_some() {
            letter_mut(ui, place).is_dropped_on = false;
            files::attach(ui, message, paths.to_vec(), Goal::Tray, tx);
        }
    })
}

/// Files dropped on the text or pasted into it: pictures go where the pointer or the caret is.
pub(super) fn onto_text(ui: &Ui, message: Message, field: El) -> El {
    if !files::can_edit(ui, message) {
        return field;
    }
    let place = Place::from(message);
    field
        .on_drop_files(move |ui: &mut Ui, paths: &[PathBuf], tx: &mut Tx| {
            let paths = paths.to_vec();
            let Some(at) = tx.drop_point() else {
                attach_at_caret(ui, message, paths, tx);
                return;
            };
            tx.text_offset_at(
                place.body_key(),
                at.window_x,
                at.window_y,
                move |ui: &mut Ui, offset, tx| match offset {
                    Some(offset) => files::attach(ui, message, paths, Goal::Text(offset), tx),
                    None => attach_at_caret(ui, message, paths, tx),
                },
            );
        })
        // In the place of the editor's own, which leaves files to the screen.
        .on_input_paste(
            move |ui: &mut Ui, content: &ClipboardContent, tx: &mut Tx| {
                let paths = content.files();
                if !paths.is_empty() {
                    attach_at_caret(ui, message, paths.to_vec(), tx);
                    return true;
                }
                if content.text().is_empty() && content.html().is_none() {
                    return false;
                }
                let body = &mut letter_mut(ui, place).body;
                body.paste(content.html(), content.text());
                editor::changed(ui, place, tx);
                true
            },
        )
}

fn attach_at_caret(ui: &mut Ui, message: Message, paths: Vec<PathBuf>, tx: &mut Tx) {
    let Some(letter) = letter(ui, message.into()) else {
        return;
    };
    let caret = letter.body.edit().range().1;
    files::attach(ui, message, paths, Goal::Text(caret), tx);
}

fn overlay(look: Look) -> El {
    let theme = look.theme;
    let ink = theme.muted_foreground;
    let edge = Some(8.0);
    row()
        .pin(edge, edge, edge, edge)
        .inert()
        .center()
        .gap(8.0)
        .radius(radius::LG)
        .border(2.0, theme.border)
        // As the web view dashes an edge this thick.
        .border_dash(6.0, 4.0)
        .fill(pct(theme.background, 0.9))
        .child(icons::stroke(&PAPERCLIP, 24.0, 2.0).color(ink))
        .child(
            text("Drop files to attach")
                .font(font::medium(font::px(16.0, 24.0)))
                .color(ink),
        )
}
