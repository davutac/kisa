//! Writing: how AI writes for the user. That is the styles, which they can change, add, and learn from
//! the mail they sent, and their instructions, which [`ai`] keeps.
//!
//! - [`learn`]: the dialog that learns, and says first what is read
//! - [`editor`]: the dialog for one style
//!
//! Kisa brings this up by itself once, in the sidebar: see `shell::style_notice`.

mod editor;
mod learn;

pub(crate) use learn::learned_in_dialog;

use super::rows::{BUTTON_SIDE, build, busy_icon, quiet};
use super::target::Setting;
use super::{Page, ai, choose, state};
use crate::data::writing_styles as data;
use crate::ui::Ui;
use kisa_contracts::{MAX_WRITING_STYLES, WritingStyle, WritingStyleId};
use kisa_kit::icons::lucide::SPARKLES;
use kisa_kit::scroll_fade::EdgeFades;
use kisa_kit::ui::ai::AiLight;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::button_group::ButtonGroup;
use kisa_kit::ui::settings::{SettingsRow, settings_page, settings_rows, settings_section};
use kisa_kit::{Look, font};
use rune::{El, Tx, text};

#[derive(Default)]
pub(super) struct State {
    open: Option<Open>,
    /// Those of the editor, which scrolls.
    fades: EdgeFades,
}

/// The dialog over the page.
enum Open {
    Learn(Box<learn::Learn>),
    Editor(Box<editor::Editor>),
}

impl State {
    pub fn is_editing(&self) -> bool {
        self.open.is_some()
    }
}

fn styles(ui: &mut Ui) -> &mut State {
    &mut state(ui).view.styles
}

pub(super) fn arrived(ui: &mut Ui) {
    crate::shell::styles_seen(ui);
    if !ui.data.writing_styles.is_loaded() {
        data::load(ui);
    }
    data::count_sent(ui, |_, _| {});
}

/// Shows the page, with the dialog that learns how the user writes.
pub(crate) fn ask_to_learn(ui: &mut Ui, tx: &mut Tx) {
    super::open(ui, Some(Page::Writing), tx);
    // What is typed in a dialog must not get lost.
    if !styles(ui).is_editing() {
        learn::open(ui, false);
    }
}

/// Shows the page, with one style open that AI has just made.
pub(crate) fn review(ui: &mut Ui, learned: Option<&WritingStyleId>, tx: &mut Tx) {
    super::open(ui, Some(Page::Writing), tx);
    // What is typed in a dialog must not get lost.
    if styles(ui).is_editing() {
        return;
    }
    let style = learned.and_then(|id| ui.data.writing_styles.get(id));
    if let Some(style) = style.cloned() {
        editor::open(ui, &style, true);
    }
}

pub(super) fn page(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let styles = &ui.data.writing_styles;
    if !styles.is_loaded() {
        return settings_page([
            settings_rows(look, [unavailable(ui, look)]),
            ai::writing_instructions(ui, look, layer),
        ]);
    }
    match &ui.main().settings.view.styles.open {
        Some(Open::Learn(learn)) => learn::dialog(ui, look, learn, layer),
        Some(Open::Editor(editor)) => editor::dialog(ui, look, editor, layer),
        None => {}
    }
    let mut list: Vec<El> = styles.all().iter().map(|it| style(look, it)).collect();
    list.push(new(ui, look));
    let mut sections = Vec::new();
    if styles.is_learning() {
        sections.push(settings_rows(look, [learning_row(ui, look)]));
    } else if styles.has_generic() {
        sections.push(settings_rows(look, [learn_row(ui, look)]));
    }
    sections.push(settings_section(
        look,
        "Your styles",
        None,
        settings_rows(look, list),
    ));
    sections.push(ai::writing_instructions(ui, look, layer));
    settings_page(sections)
}

fn unavailable(ui: &Ui, look: Look) -> El {
    let Some(error) = ui.data.writing_styles.error() else {
        return SettingsRow::new(look, "Loading writing styles…").build(look);
    };
    SettingsRow::new(look, "Writing styles are unavailable")
        .description(look, error)
        .action(
            Button::new("styles-again")
                .label("Try again")
                .variant(Variant::Secondary)
                .on_press(quiet(data::load))
                .build(look),
        )
        .build(look)
}

/// The dialog that started it can be closed, so the page shows it too.
fn learning_row(ui: &Ui, look: Look) -> El {
    let button = Button::new("styles-stop")
        .label("Stop")
        .name("Stop learning how you write")
        .variant(Variant::Ghost)
        .on_press(crate::shell::stop_learning);
    let row = SettingsRow::new(look, "Learning how you write…")
        .description(
            look,
            "This can take a few minutes. You can close Settings; Kisa says in the sidebar when it is \
             done.",
        )
        .action(
            ButtonGroup::new()
                .ai(AiLight::Working)
                .child(busy_icon(look, button, &SPARKLES, true).build(look))
                .build(look),
        );
    build(ui, look, Setting::LearnStyles, row)
}

/// Rewriting the styles that Kisa came with. It is gone once the user has made all of them their own.
fn learn_row(ui: &Ui, look: Look) -> El {
    let row = SettingsRow::new(look, "Make AI sound like you");
    let row = if data::reader(&ui.data.ai).is_none() {
        row.description(
            look,
            "AI can learn how you write from emails you sent. Choose a provider first.",
        )
        .action(
            Button::new("styles-provider")
                .label("Choose provider")
                .variant(Variant::Secondary)
                .on_press(|ui: &mut Ui, tx: &mut Tx| choose(ui, Page::Ai, tx))
                .build(look),
        )
    } else {
        let button = Button::new("styles-learn")
            .label("Learn")
            .icon(&SPARKLES)
            .px(BUTTON_SIDE)
            .name("Learn how you write from emails you sent")
            .variant(Variant::Ghost)
            .on_press(quiet(|ui| learn::open(ui, false)));
        row.description(
            look,
            "AI can learn how you write from emails you sent, and rewrite the styles you have not \
             changed.",
        )
        .action(
            ButtonGroup::new()
                .ai(AiLight::Resting)
                .child(button.build(look))
                .build(look),
        )
    };
    build(ui, look, Setting::LearnStyles, row)
}

fn style(look: Look, style: &WritingStyle) -> El {
    // The first lines say enough to tell one from another.
    let about = text(style.instructions.replace("\n\n", "\n"))
        .font(font::sized(14.0, font::leading::SNUG))
        .color(look.theme.muted_foreground)
        .max_lines(2);
    let id = style.id.clone();
    SettingsRow::new(look, &style.name)
        .child(about)
        .action(
            Button::new(format!("style-{id}-edit"))
                .label("Edit")
                .name(format!("Edit {}", style.name))
                .variant(Variant::Secondary)
                .on_press(quiet(move |ui| {
                    if let Some(style) = ui.data.writing_styles.get(&id).cloned() {
                        editor::open(ui, &style, false);
                    }
                }))
                .build(look),
        )
        .build(look)
        .key(format!("style-{}", style.id))
}

fn new(ui: &Ui, look: Look) -> El {
    let is_full = ui.data.writing_styles.all().len() >= MAX_WRITING_STYLES;
    let has_model = data::reader(&ui.data.ai).is_some();
    // One is learned at a time.
    let is_learning = ui.data.writing_styles.is_learning();
    let about = if is_full {
        format!("There can be {MAX_WRITING_STYLES}. Delete one to add another.")
    } else if has_model {
        "Describe a way you write, and AI learns it from emails you sent like that.".to_owned()
    } else {
        "Describe how your emails should sound.".to_owned()
    };
    let button = Button::new("styles-new")
        .label("New style")
        .variant(Variant::Secondary)
        .disabled(is_full || is_learning)
        .on_press(quiet(move |ui| {
            if has_model {
                learn::open(ui, true);
            } else {
                editor::open_blank(ui);
            }
        }))
        .build(look);
    build(
        ui,
        look,
        Setting::NewStyle,
        SettingsRow::new(look, "Add a style")
            .description(look, &about)
            .action(button),
    )
}

/// The dialog to add a style with, described and with what it learned.
#[cfg(feature = "scenes")]
pub(super) fn show_dialog(ui: &mut Ui, is_new: bool) {
    learn::open(ui, is_new);
}

#[cfg(feature = "scenes")]
pub(super) fn show_learned(ui: &mut Ui, description: &str, tx: &mut Tx) {
    learn::open(ui, true);
    learn::describe(ui, description, tx);
}

#[cfg(feature = "scenes")]
pub(super) fn close_dialog(ui: &mut Ui) {
    styles(ui).open = None;
}

#[cfg(test)]
pub(super) mod testing {
    pub(in crate::settings) use super::learn::{open_and_leave_out, start};
}
