//! The text of a letter over its formatting buttons.

use super::letter::{Letter, Message, Place, letter, letter_mut, sender};
use super::{drop, files, toolbar};
use crate::templates::{SlashEditor, SlashMenu, slash_menu};
use crate::ui::Ui;
use kisa_composer::{ComposerDoc, EditorColors, EditorOptions, FindImage, composer_editor};
use kisa_kit::Look;
use kisa_kit::ui::field_menu::field_menu;
use rune::{Cx, El, Tx, col, el};

const PADDING: f32 = 16.0;

pub(crate) struct EditorWords {
    pub label: &'static str,
    pub placeholder: &'static str,
}

/// The editor over its toolbar, whose right side takes `end`. For a form that is not mail: it has no
/// menu of templates and takes no files.
pub(crate) fn body(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    place: Place,
    words: &EditorWords,
    end: Vec<El>,
    layer: &mut Vec<El>,
) -> El {
    let Some(letter) = letter(ui, place) else {
        return el();
    };
    let editor = text(look, cx, place, letter, words, None);
    let tools = toolbar::view(ui, look, cx, place, end, layer);
    stack(look, editor, Vec::new(), tools)
}

/// The text of a message. In a new email a slash opens the menu of templates.
pub(super) fn message(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    message: Message,
    words: &EditorWords,
    layer: &mut Vec<El>,
) -> El {
    let place = message.into();
    let Some(letter) = letter(ui, place) else {
        return el();
    };
    let images = files::find_image(ui, message);
    let editor = text(look, cx, place, letter, words, images);
    let editor = drop::onto_text(ui, message, editor);
    if message != Message::New {
        return editor;
    }
    let of = SlashEditor {
        key: place.body_key(),
        doc: &letter.body,
        menu: &letter.slash,
        account_id: sender(ui, place),
    };
    slash_menu(
        ui,
        look,
        cx,
        &of,
        editor,
        body_of(place),
        slash_of,
        move |ui: &mut Ui, tx| changed(ui, place, tx),
        super::apply_template,
        layer,
    )
}

/// The text over its `parts` and the tools. The text takes what is left. Each part brings the line
/// [`under`] it.
pub(super) fn stack(look: Look, text: El, parts: Vec<El>, tools: El) -> El {
    col()
        .items_stretch()
        .grow(1.0)
        .child(under(look, text.grow(1.0)))
        .children(parts)
        .child(tools)
}

/// A part of the [`stack`] with the line that ends it.
pub(super) fn under(look: Look, part: El) -> El {
    part.border_sides([0.0, 0.0, 1.0, 0.0], look.theme.border)
}

fn text(
    look: Look,
    cx: &mut Cx<Ui>,
    place: Place,
    letter: &Letter,
    words: &EditorWords,
    find_image: Option<FindImage>,
) -> El {
    let theme = look.theme;
    let key = place.body_key();
    let options = EditorOptions {
        colors: EditorColors {
            text: theme.foreground,
            muted: theme.muted,
            muted_text: theme.muted_foreground,
            border: theme.border,
            primary: theme.primary,
            selection: look.selection,
        },
        placeholder: words.placeholder.to_owned(),
        label: words.label.to_owned(),
        enabled: !letter.is_locked(),
        find_image,
        width: cx
            .layout_with(key, |rect| rect[2] - 2.0 * PADDING)
            .unwrap_or(f32::INFINITY),
    };
    let field = composer_editor(
        key,
        &letter.body,
        &options,
        body_of(place),
        move |ui: &mut Ui, tx: &mut Tx| changed(ui, place, tx),
    );
    field_menu(field, Some(letter.body.edit()))
        .px(PADDING)
        .py(8.0)
}

fn slash_of(ui: &mut Ui) -> &mut SlashMenu {
    &mut letter_mut(ui, Place::New).slash
}

/// A closure of its own kind, so that it may return what it borrows.
fn body_of(place: Place) -> impl Fn(&mut Ui) -> &mut ComposerDoc + Clone + 'static {
    move |ui| &mut letter_mut(ui, place).body
}

/// The user changed the text.
pub(super) fn changed(ui: &mut Ui, place: Place, tx: &mut Tx) {
    letter_mut(ui, place).body_changed();
    if let Place::Reply(win) = place {
        crate::reply::changed(ui, win, tx);
    }
}
