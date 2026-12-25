//! The dialog for one style: its name, how AI should write in it, and the passages from sent mail that
//! show it.

use super::super::rows::{FieldLook, field};
use super::{Open, State, styles};
use crate::data::writing_styles as data;
use crate::ui::Ui;
use crate::windows::{MAIN, TITLEBAR_HEIGHT};
use kisa_contracts::{
    MAX_STYLE_INSTRUCTIONS_LENGTH, MAX_STYLE_NAME_LENGTH, StyleExample, StyleExampleId,
    WritingStyle, WritingStyleId, WritingStyleInput,
};
use kisa_kit::icons::lucide::X;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_y};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::dialog::Dialog;
use kisa_kit::ui::field::{Field, field_description, field_error, field_label};
use kisa_kit::ui::input::Input;
use kisa_kit::{Look, font};
use kisa_text::whitespace::trim;
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use uuid::Uuid;

/// What stays free over and under the dialog, besides the titlebar.
const OVER: f32 = 12.0;
/// The height of what does not scroll: the title, an error and the buttons.
const AROUND: f32 = 152.0;

pub(super) struct Editor {
    id: WritingStyleId,
    kind: Kind,
    name: TextEdit,
    instructions: TextEdit,
    /// Examples that go with the next save.
    removed: Vec<StyleExampleId>,
    is_saving: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It is not saved yet.
    New,
    /// AI has just made it, for the user to look over.
    Learned,
    Existing,
}

pub(super) fn open(ui: &mut Ui, style: &WritingStyle, is_learned: bool) {
    let editor = Editor {
        id: style.id.clone(),
        kind: if is_learned {
            Kind::Learned
        } else {
            Kind::Existing
        },
        name: TextEdit::new(style.name.clone()),
        instructions: TextEdit::new(style.instructions.clone()),
        removed: Vec::new(),
        is_saving: false,
        error: None,
    };
    *styles(ui) = State {
        open: Some(Open::Editor(Box::new(editor))),
        ..State::default()
    };
}

/// A style that the user writes without AI.
pub(super) fn open_blank(ui: &mut Ui) {
    let id = WritingStyleId::new(Uuid::new_v4().to_string()).expect("an id is not empty");
    let editor = Editor {
        id,
        kind: Kind::New,
        name: TextEdit::new(""),
        instructions: TextEdit::new(""),
        removed: Vec::new(),
        is_saving: false,
        error: None,
    };
    *styles(ui) = State {
        open: Some(Open::Editor(Box::new(editor))),
        ..State::default()
    };
}

fn editor(ui: &mut Ui) -> Option<&mut Editor> {
    match &mut styles(ui).open {
        Some(Open::Editor(editor)) => Some(editor),
        _ => None,
    }
}

fn close(ui: &mut Ui, _: &mut Tx) {
    styles(ui).open = None;
}

/// The examples are read from the style itself: those of an account that was disconnected are gone.
fn kept<'a>(ui: &'a Ui, editor: &Editor) -> Vec<&'a StyleExample> {
    let style = ui.data.writing_styles.get(&editor.id);
    let examples = style.map_or(&[][..], |style| &style.examples);
    let is_kept = |example: &&StyleExample| !editor.removed.contains(&example.id);
    examples.iter().filter(is_kept).collect()
}

fn is_changed(ui: &Ui, editor: &Editor) -> bool {
    let Some(style) = ui.data.writing_styles.get(&editor.id) else {
        return true;
    };
    trim(&editor.name.text) != style.name
        || trim(&editor.instructions.text) != style.instructions
        || kept(ui, editor).len() != style.examples.len()
}

fn is_complete(editor: &Editor) -> bool {
    !trim(&editor.name.text).is_empty() && !trim(&editor.instructions.text).is_empty()
}

fn save(ui: &mut Ui, _: &mut Tx) {
    let Some(Open::Editor(open)) = &ui.main().settings.view.styles.open else {
        return;
    };
    if open.is_saving || !is_complete(open) || !is_changed(ui, open) {
        return;
    }
    let input = WritingStyleInput {
        id: open.id.clone(),
        name: trim(&open.name.text).to_owned(),
        instructions: trim(&open.instructions.text).to_owned(),
        kept_examples: kept(ui, open).into_iter().map(|it| it.id).collect(),
    };
    let id = open.id.clone();
    if let Some(editor) = editor(ui) {
        editor.is_saving = true;
        editor.error = None;
    }
    data::save(ui, MAIN, input, move |ui, reply, tx| {
        // The dialog of another style may be open by now.
        let editor = editor(ui).filter(|editor| editor.id == id && editor.is_saving);
        match (editor, reply) {
            (Some(_), Ok(_)) => styles(ui).open = None,
            (Some(editor), Err(error)) => {
                editor.is_saving = false;
                editor.error = Some(error.message().to_owned());
            }
            (None, Ok(_)) => {}
            (None, Err(error)) => ui.show_error(MAIN, error.message(), tx),
        }
        tx.animated();
    });
}

fn delete(ui: &mut Ui, id: WritingStyleId, name: &str) {
    let question = Question::new("Delete this writing style?")
        .subject(name)
        .description("Emails you wrote in it stay as they are.")
        .confirm_label("Delete")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| {
            if !yes {
                return;
            }
            if editor(ui).is_some_and(|editor| editor.id == id) {
                styles(ui).open = None;
            }
            data::delete(ui, MAIN, id);
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

pub(super) fn dialog(ui: &Ui, look: Look, editor: &Editor, layer: &mut Vec<El>) {
    let (title, about) = match editor.kind {
        Kind::New => ("New writing style", "Tell AI how your emails should sound."),
        Kind::Learned => (
            "Your new writing style",
            "This is what AI learned from your emails. Change what does not sound like you.",
        ),
        Kind::Existing => (
            "Edit writing style",
            "Tell AI how your emails should sound in this style.",
        ),
    };
    let examples = kept(ui, editor);
    let mut form = col()
        .key("style-form")
        .items_stretch()
        .gap(16.0)
        // Room for the rings of the fields, which the scrolling would cut.
        .padding(3.0)
        .mx(-3.0)
        .my(-3.0)
        .scroll(ScrollSpec::default())
        .min_h(0.0)
        .shrink()
        .child(name(look, editor))
        .child(instructions(look, editor));
    if !examples.is_empty() {
        form = form.child(example_list(look, &examples, editor.is_saving));
    }
    let mut dialog = Dialog::new("edit-style", title)
        .description(about)
        .width(576.0)
        .closable(!editor.is_saving)
        .child(
            scroll_fade_y(
                look,
                form,
                ui.main().settings.view.styles.fades,
                [FadeSize::Auto; 2],
                |ui: &mut Ui| &mut styles(ui).fades,
            )
            .max_h((look.window.1 - 2.0 * (TITLEBAR_HEIGHT + OVER) - AROUND).max(160.0)),
        );
    if let Some(error) = &editor.error {
        dialog = dialog.child(field_error(look, error.clone()));
    }
    let is_changed = is_changed(ui, editor);
    let delete_button = (editor.kind != Kind::New).then(|| {
        let id = editor.id.clone();
        let name = ui.data.writing_styles.get(&id);
        let name = name.map_or_else(String::new, |style| style.name.clone());
        Button::new("edit-style-delete")
            .label("Delete")
            .variant(Variant::Destructive)
            .disabled(editor.is_saving)
            .on_press(move |ui: &mut Ui, _: &mut Tx| delete(ui, id.clone(), &name))
            .build(look)
            .min_w(64.0)
    });
    // What AI made is saved already.
    let is_done = editor.kind == Kind::Learned && !is_changed;
    let cancel = (!is_done).then(|| {
        Button::new("edit-style-cancel")
            .label("Cancel")
            .variant(Variant::Secondary)
            .disabled(editor.is_saving)
            .on_press(close)
            .build(look)
            .min_w(64.0)
    });
    let go = Button::new("edit-style-save").label(if is_done { "Done" } else { "Save" });
    let go = if is_done {
        go.on_press(close)
    } else {
        go.disabled(editor.is_saving || !is_changed || !is_complete(editor))
            .on_press(save)
    };
    dialog
        .child(
            row()
                .items_center()
                .gap(8.0)
                .directional_focus()
                .children(delete_button)
                .child(el().grow(1.0))
                .children(cancel)
                .child(go.build(look).min_w(64.0)),
        )
        .build(look, true, close, layer);
}

fn name(look: Look, editor_state: &Editor) -> El {
    let input = Input::new("edit-style-name", &editor_state.name)
        .name("Name")
        .spellcheck()
        .placeholder("Friendly professional")
        .on_submit(save)
        .with(|field| field.on_edit_opt(|ui: &mut Ui| editor(ui).map(|editor| &mut editor.name)));
    let input = if editor_state.kind == Kind::New {
        input.autofocus()
    } else {
        input
    };
    let field_look = FieldLook {
        max: MAX_STYLE_NAME_LENGTH,
        disabled: editor_state.is_saving,
        ..FieldLook::default()
    };
    Field::new(field(look, input, field_look))
        .label("Name")
        .build(look)
}

fn instructions(look: Look, editor_state: &Editor) -> El {
    let input = Input::new("edit-style-instructions", &editor_state.instructions)
        .name("How AI should write")
        .spellcheck()
        .placeholder(
            "Short sentences, first names, and no exclamation marks. Close with \"Best, Sam\".",
        )
        .font(font::XS_RELAXED)
        .with(|field| {
            field.on_edit_opt(|ui: &mut Ui| editor(ui).map(|editor| &mut editor.instructions))
        });
    let most = (look.window.1 - 2.0 * TITLEBAR_HEIGHT - 400.0).clamp(140.0, 280.0);
    let field_look = FieldLook {
        max: MAX_STYLE_INSTRUCTIONS_LENGTH,
        disabled: editor_state.is_saving,
        area: Some((140.0, most)),
        ..FieldLook::default()
    };
    Field::new(field(look, input, field_look))
        .label("How AI should write")
        .build(look)
}

/// They are the user's own words, so they can only go.
fn example_list(look: Look, examples: &[&StyleExample], is_disabled: bool) -> El {
    let theme = look.theme;
    let count = examples.len();
    let rows = examples.iter().enumerate().map(|(at, example)| {
        let id = example.id;
        let remove = Button::icon_only(
            format!("edit-style-example-{}", id.0),
            format!("Remove example {} of {count}", at + 1),
            &X,
        )
        .size(Size::IconXs)
        .ink(theme.muted_foreground)
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            if let Some(editor) = editor(ui) {
                editor.removed.push(id);
                tx.animated();
            }
        })
        .build(look)
        .help("Remove example");
        row()
            .key(format!("style-example-{}", id.0))
            .role("listitem")
            .items_start()
            .gap(8.0)
            .radius(radius::MD)
            .fill(theme.muted)
            .pl(12.0)
            .pr(6.0)
            .py(6.0)
            .child(
                text(example.text.clone())
                    .font(font::XS_RELAXED)
                    .color(theme.foreground)
                    .wrap()
                    .grow(1.0)
                    .shrink()
                    .flex_basis(0.0)
                    .min_w(0.0)
                    .py(3.0),
            )
            .child(remove)
    });
    col()
        .items_stretch()
        .gap(8.0)
        .child(field_label(look, "Examples from your emails").a11y_hidden())
        .child(field_description(
            look,
            "They go along when AI writes for you. Remove any you would rather keep to yourself.",
        ))
        .child(
            col()
                .items_stretch()
                .gap(8.0)
                .role("list")
                .label("Examples from your emails")
                .children(rows),
        )
}
