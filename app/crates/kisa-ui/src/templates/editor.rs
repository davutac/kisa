//! The form: the name over From, the recipients, the subject and the body.

use super::variables::{self, Target};
use super::{State, actions};
use crate::compose::editor::{self, EditorWords};
use crate::compose::fields;
use crate::compose::letter::Place;
use crate::hotkeys::Command;
use crate::scheduled::quiet::{Quiet, quiet_destructive};
use crate::shell::tip::Tip;
use crate::ui::Ui;
use kisa_composer::{EditorColors, SubjectDoc, subject_editor};
use kisa_kit::icons;
use kisa_kit::icons::lucide::{CIRCLE_ALERT, TRASH_2};
use kisa_kit::paint::radius;
use kisa_kit::ui::field_menu::field_menu;
use kisa_kit::ui::input::Input;
use kisa_kit::{Look, font};
use rune::{Cx, El, Key, LiveRegion, ScrollSpec, Side, Tx, col, el, row, text};

pub(super) const NAME: &str = "template-name";
pub(super) const SUBJECT: &str = "template-subject";
const DELETE: &str = "template-delete";
const NAME_ERROR: &str = "template-name-error";

pub(super) fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let words = EditorWords {
        label: "Template body",
        placeholder: "Write the template body",
    };
    let insert = variables::button(look, Target::Message);
    let body = editor::body(ui, look, cx, Place::Template, &words, vec![insert], layer)
        .min_h(160.0)
        .grow(1.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], look.theme.border)
        .border_layout();
    col()
        .key("template-form")
        .role("form")
        .label("Template")
        .scroll(ScrollSpec::default())
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_stretch()
        .child(header(ui, look, layer))
        .child(fields::from_picker(ui, look, cx, Place::Template, layer))
        .child(fields::recipients(ui, look, Place::Template, layer))
        .child(subject(ui, look))
        .child(body)
}

fn header(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let state = &ui.main().templates;
    let mut input = Input::new(NAME, &state.name)
        .name("Name")
        .placeholder("Template name")
        .spellcheck()
        .font(font::tight(font::semibold(font::LG)))
        .invalid(state.name_error.is_some())
        .on_edit(|ui: &mut Ui| &mut ui.main_mut().templates.name)
        .on_change(|ui: &mut Ui, _| {
            ui.main_mut().templates.name_error = None;
            actions::follow(ui);
        })
        .on_submit(|ui: &mut Ui, tx| actions::save(ui, tx));
    if let Some(error) = state.name_error {
        input = input.description(error);
    }
    let mut input = input.bare(look);
    if state.name_error.is_some() {
        input = input.color(theme.destructive);
    }
    let name = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(32.0)
        .items_center()
        .child(input)
        .children(state.name_error.map(|error| wrong(ui, look, layer, error)));
    let delete = quiet_destructive(
        look,
        DELETE.to_owned(),
        "Delete template".to_owned(),
        &TRASH_2,
        &Quiet {
            ink: theme.foreground,
            icon: 14.0,
            edge: 0.0,
            radius: radius::MD,
        },
    )
    .disabled(!actions::can_delete(ui))
    .focusable_when_disabled()
    .on_press(|ui: &mut Ui, _: &mut Tx| actions::ask_to_delete(ui))
    .build(look)
    .size(28.0, 28.0);
    let delete = Tip::new(Side::Bottom, "Delete template")
        .command(Command::TemplatesDelete)
        .on(ui, look, layer, DELETE, delete);
    row()
        .items_center()
        .gap(8.0)
        .py(12.0)
        .pr(12.0)
        .pl(16.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], theme.border)
        .border_layout()
        .child(name)
        .child(delete)
}

/// What is wrong with the name: read out as it appears, shown under the pointer.
fn wrong(ui: &Ui, look: Look, layer: &mut Vec<El>, error: &'static str) -> El {
    let theme = look.theme;
    let mark = row()
        .key(NAME_ERROR)
        .size(24.0, 24.0)
        .center()
        .radius(radius::MD)
        .focusable(true)
        .focus_ring(2.0, 0.0, theme.destructive)
        .label(error)
        .live_region(LiveRegion::Assertive)
        .child(icons::stroke(&CIRCLE_ALERT, 14.0, 2.0).color(theme.destructive));
    Tip::new(Side::Top, error).on(ui, look, layer, NAME_ERROR, mark)
}

/// A closure of its own kind, so that it may return what it borrows.
fn subject_of(ui: &mut Ui) -> &mut SubjectDoc {
    &mut ui.main_mut().templates.subject
}

fn subject(ui: &Ui, look: Look) -> El {
    let theme = look.theme;
    let state: &State = &ui.main().templates;
    let colors = EditorColors {
        text: theme.foreground,
        muted: theme.muted,
        muted_text: theme.muted_foreground,
        border: theme.border,
        primary: theme.primary,
        selection: look.selection,
    };
    let input = subject_editor(
        SUBJECT,
        &state.subject,
        colors,
        font::XS_RELAXED,
        subject_of,
        |ui: &mut Ui, _: &mut Tx| actions::follow(ui),
    );
    let input = field_menu(input, Some(state.subject.edit()))
        .label("Subject")
        .no_focus_ring()
        .grow(1.0)
        .min_w(0.0)
        .pl(2.0)
        .on_key_preview(|ui: &mut Ui, event, tx| {
            // Return saves, whatever is held with it. The rest has no place in a subject.
            if event.key == Key::Enter {
                if !event.is_command_chord() {
                    actions::save(ui, tx);
                    return true;
                }
                return false;
            }
            SubjectDoc::blocks_key(event)
        });
    let label = el()
        .w(40.0)
        .mr(8.0)
        .child(
            text("Subject")
                .font(font::medium(font::XS_RELAXED))
                .color(theme.muted_foreground)
                .a11y_hidden(),
        )
        .on_press(|_: &mut Ui, tx: &mut Tx| tx.focus(SUBJECT, false));
    row()
        .h(40.0)
        .px(16.0)
        .items_center()
        .child(label)
        .child(input)
        .child(variables::button(look, Target::Subject).mr(-4.4))
}
