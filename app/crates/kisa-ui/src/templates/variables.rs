//! The dialog that puts a variable into the subject or the body, with what each reads now.

use super::editor::SUBJECT;
use super::slash;
use crate::compose::letter::Place;
use crate::ui::Ui;
use kisa_contracts::EpochMs;
use kisa_kit::icons::lucide::BRACES;
use kisa_kit::paint::{hairline, radius};
use kisa_kit::popup::{dialog_backdrop, dialog_layer, dialog_panel};
use kisa_kit::theme::pct;
use kisa_kit::ui::button::Button;
use kisa_kit::ui::command::{Command, CommandParts, CommandState, command_field};
use kisa_kit::ui::kbd::key_words;
use kisa_kit::ui::picks::Pick;
use kisa_kit::{Look, font};
use kisa_shared::template::{VariableGroup, VariableInsertion, variable_insertions};
use kisa_text::whitespace::trim;
use rune::{Align, El, Key, Mods, Tx, col, row, text};
use rune_headless::Dialog;

/// The search field. The list under it goes round at its ends.
const SEARCH: &str = "template-variable-search";
const WIDTH: f32 = 576.0;
/// Under the titlebar.
const TOP: f32 = 42.0 + 16.0;
const LIST_HEIGHT: f32 = 384.0;

/// The field a variable goes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Subject,
    Message,
}

impl Target {
    fn label(self) -> &'static str {
        match self {
            Self::Subject => "Insert variable in subject",
            Self::Message => "Insert variable in message",
        }
    }

    fn button(self) -> &'static str {
        match self {
            Self::Subject => "template-subject-variables",
            Self::Message => "template-body-variables",
        }
    }

    fn editor(self) -> &'static str {
        match self {
            Self::Subject => SUBJECT,
            Self::Message => Place::Template.body_key(),
        }
    }
}

#[derive(Default)]
pub(super) struct Picker {
    open: Option<Target>,
    search: CommandState,
    /// When it was opened, so that the times in it stand still.
    now: EpochMs,
}

impl Picker {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

/// The button that opens it.
pub(super) fn button(look: Look, target: Target) -> El {
    let ink = match target {
        Target::Subject => look.theme.muted_foreground,
        Target::Message => look.theme.foreground,
    };
    Button::icon_only(target.button(), target.label(), &BRACES)
        .ink(ink)
        .on_press(move |ui: &mut Ui, _: &mut Tx| open(ui, target))
        .build(look)
        .help(target.label())
}

pub(super) fn open(ui: &mut Ui, target: Target) {
    let now = ui.clock.now();
    ui.main_mut().templates.variables = Picker {
        open: Some(target),
        search: CommandState::default(),
        now,
    };
}

fn close(ui: &mut Ui) {
    ui.main_mut().templates.variables.open = None;
}

fn insert(ui: &mut Ui, target: Target, expression: &str, tx: &mut Tx) {
    close(ui);
    let state = &mut ui.main_mut().templates;
    match target {
        Target::Subject => state.subject.insert_variable(expression),
        Target::Message => state
            .letter
            .edit_body(|doc| doc.insert_variable(expression)),
    }
    tx.focus(target.editor(), false);
}

/// A variable is found by its name, what is between its braces, what it is for and what it reads.
fn answers(query: &str, variable: &VariableInsertion, preview: &str) -> bool {
    [
        variable.label,
        variable.expression,
        variable.description,
        preview,
    ]
    .iter()
    .any(|words| words.to_lowercase().contains(query))
}

/// The dialog, while it is open.
pub(super) fn dialog(ui: &Ui, look: Look, layer: &mut Vec<El>) {
    let state = &ui.main().templates;
    let Some(target) = state.variables.open else {
        return;
    };
    let Some(input) = state.current() else {
        return;
    };
    let dates = ui.clock.dates();
    let mut context = slash::context(ui, &input, None, &dates);
    context.now = state.variables.now;

    let query = trim(&state.variables.search.query.text).to_lowercase();
    let found: Vec<(&VariableInsertion, String)> = variable_insertions()
        .iter()
        .map(|variable| (variable, variable.preview(&context)))
        .filter(|(variable, preview)| answers(&query, variable, preview))
        .collect();

    let mut command = Command::new(SEARCH, "Search variables")
        .placeholder("Search variables")
        .max_height(Some(LIST_HEIGHT))
        .on_escape(|ui: &mut Ui, _| close(ui))
        .on_key({
            let ids: Vec<&str> = found.iter().map(|(one, _)| one.expression).collect();
            move |ui: &mut Ui, event, lit, tx| {
                let to = match (&event.key, ids.first(), ids.last()) {
                    (Key::Down, Some(first), last) if lit == last.copied() => first,
                    (Key::Up, first, Some(last)) if lit == first.copied() => last,
                    _ => return false,
                };
                if event.mods != Mods::default() {
                    return false;
                }
                let search = &mut ui.main_mut().templates.variables.search;
                search.highlight.set(*to);
                tx.scroll_into_view_in(format!("{SEARCH}-list"), format!("{SEARCH}-list-{to}"));
                true
            }
        });
    for group in VariableGroup::ALL {
        let picks = found
            .iter()
            .filter(|(variable, _)| variable.group == group)
            .map(|(variable, preview)| pick(target, variable, preview.clone()));
        command = command.group(group.label(), picks);
    }
    let theme = look.theme;
    let CommandParts { input, list } = command.parts(look, &state.variables.search, |ui| {
        &mut ui.main_mut().templates.variables.search
    });
    let list = if found.is_empty() {
        row().justify_center().py(24.0).child(
            text("No variable answers to that name.")
                .font(font::XS_RELAXED)
                .color(theme.popover_foreground),
        )
    } else {
        list.px(4.0).py(8.0)
    };
    let keys = ["↑↓ navigate", "↵ insert", "esc close"];
    let foot = row()
        .items_center()
        .gap(12.0)
        .px(16.0)
        .py(8.0)
        .fill(theme.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], pct(theme.border, 0.4))
        .children(keys.map(|key| key_words(look, key, font::sized(10.0, font::leading::NORMAL))));

    let (wide, high) = look.window;
    let panel = hairline(
        col()
            .items_stretch()
            .w(WIDTH.min(wide - 32.0))
            .max_h((high - TOP - 16.0).max(0.0))
            .radius(radius::XL)
            .clip_rounded(radius::XL)
            .fill(theme.popover),
        theme.foreground,
    )
    .child(Dialog::focus_shield())
    .child(
        col()
            .items_stretch()
            .px(4.0)
            .pt(4.0)
            .child(command_field(look, input)),
    )
    .child(list)
    .child(foot);

    Dialog::new("template-variables")
        .open(true)
        .label(target.label())
        .description("Search template variables and preview their current values.")
        .focus_return(target.button())
        .scrim(dialog_backdrop(look))
        .layer_box(dialog_layer(look).justify_start().pt(TOP))
        .content(dialog_panel(panel))
        .on_close_tx(|ui: &mut Ui, _: &mut Tx| close(ui))
        .build(layer);
}

fn small(words: impl Into<String>) -> El {
    text(words.into()).font(font::sized(10.0, font::leading::NORMAL))
}

fn pick(target: Target, variable: &'static VariableInsertion, preview: String) -> Pick<Ui> {
    Pick::new(variable.expression, variable.label)
        .shape(|row| row.items_start().gap(16.0).py(8.0))
        .content(move |look, is_lit| {
            let theme = look.theme;
            let words = col()
                .items_start()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(variable.label)
                        .font(font::medium(font::XS_RELAXED))
                        .color(theme.popover_foreground),
                )
                .child(
                    text(format!("{{{{{}}}}}", variable.expression))
                        .font(font::sized(10.0, font::leading::NORMAL).mono())
                        .color(theme.muted_foreground),
                )
                .child(small(variable.description).color(theme.muted_foreground));
            let reads = col()
                .items_end()
                .max_w(192.0)
                .gap(2.0)
                .child(
                    text("PREVIEW")
                        .font(font::medium(font::sized(9.0, font::leading::NORMAL)))
                        .color(if is_lit {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        }),
                )
                .child(
                    text(preview.clone())
                        .font(font::XS)
                        .color(theme.foreground)
                        .align(Align::End)
                        .truncate(),
                );
            vec![words, reads]
        })
        .on_choose(move |ui: &mut Ui, tx| insert(ui, target, variable.expression, tx))
}
