//! The list of templates beside the form, and its search.

use super::actions;
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use kisa_contracts::Template;
use kisa_kit::icons;
use kisa_kit::icons::lucide::SEARCH;
use kisa_kit::island::still;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_y};
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::input_group::InputGroup;
use kisa_kit::ui::kbd::{kbd, kbd_in_field};
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use kisa_kit::{Look, font};
use kisa_text::whitespace::{collapse, trim};
use rune::{Color, El, ScrollSpec, Tx, col, row, text};

const SEARCH_FIELD: &str = "templates-search";
const LIST: &str = "templates-list";
/// The shortcut in the search field needs a list this wide.
const ROOM_FOR_HINT: f32 = 208.0;
const SUMMARY: usize = 100;

pub(super) fn focus_search(ui: &mut Ui, tx: &mut Tx) {
    let query = &mut ui.main_mut().templates.query;
    query.set_selection(0, query.text.len());
    tx.focus(SEARCH_FIELD, true);
}

/// Brings the open template's row into view, after another was opened.
pub(super) fn reveal(ui: &Ui, tx: &mut Tx) {
    if let Some(id) = ui.main().templates.open_id() {
        tx.scroll_into_view_in(LIST, format!("template-row-{id}"));
    }
}

pub(super) fn view(ui: &Ui, look: Look) -> El {
    col()
        .role("complementary")
        .w_frac(SHARE)
        .min_w(LEAST)
        .max_w(MOST)
        .items_stretch()
        .child(
            col()
                .items_stretch()
                .pt(4.0)
                .pr(2.0)
                .pb(4.0)
                .pl(16.0)
                .child(search(ui, look)),
        )
        .child(list(ui, look))
        .child(footer(look))
}

const SHARE: f32 = 0.31;
const LEAST: f32 = 168.0;
const MOST: f32 = 256.0;

/// How wide the list is in the window as it is.
fn width(ui: &Ui, look: Look) -> f32 {
    let sidebar = if ui.prefs.sidebar_open() {
        ui.prefs.sidebar_width()
    } else {
        0.0
    };
    ((look.window.0 - sidebar) * SHARE).clamp(LEAST, MOST)
}

fn search(ui: &Ui, look: Look) -> El {
    let query = &ui.main().templates.query;
    let input = Input::new(SEARCH_FIELD, query)
        .name(Command::TemplatesFocusSearch.label())
        .placeholder("Search templates")
        .font(font::LIST)
        .on_edit(|ui: &mut Ui| &mut ui.main_mut().templates.query);
    let mut group = InputGroup::new(input).height(32.0).start(
        icons::stroke(&SEARCH, 14.0, 1.65)
            .color(look.theme.muted_foreground)
            .a11y_hidden(),
    );
    let hints = hotkeys::hint(ui, Command::TemplatesFocusSearch);
    if query.text.is_empty() && !hints.is_empty() && width(ui, look) > ROOM_FOR_HINT {
        let caps = hints.into_iter().map(|hint| kbd_in_field(look, hint));
        group = group.end_tight(row().gap(4.0).children(caps).a11y_hidden());
    }
    group.build(look)
}

fn list(ui: &Ui, look: Look) -> El {
    let theme = look.theme;
    let state = &ui.main().templates;
    let mut rows = actions::found(ui).peekable();
    let content = if ui.data.templates.is_loading() {
        note(look)
            .child(spinner(look, 14.0).color(theme.muted_foreground))
            .child(line("Loading templates…").color(theme.muted_foreground))
    } else if rows.peek().is_none() {
        note(look).child(line("No matching templates.").color(theme.muted_foreground))
    } else {
        col()
            .role("list")
            .label("Template list")
            .items_stretch()
            .gap(2.0)
            .children(rows.map(|template| {
                let is_open = state.open_id() == Some(&template.input.id);
                item(look, template, is_open)
            }))
    };
    let scroller = col()
        .key(LIST)
        .scroll(ScrollSpec::default())
        .scroll_margin(20.0)
        .items_stretch()
        .pt(4.0)
        .pr(2.0)
        .pb(8.0)
        .pl(16.0)
        .child(content);
    let scroller = scroll_fade_y(
        look,
        scroller,
        state.fades,
        [FadeSize::Points(12.0); 2],
        |ui: &mut Ui| &mut ui.main_mut().templates.fades,
    );
    scroll_area(look, LIST, &state.bar, BarLook::Plain, scroller).grow(1.0)
}

fn note(_look: Look) -> El {
    row().items_center().gap(8.0).px(8.0).py(8.0)
}

fn line(words: &str) -> El {
    text(words.to_owned()).font(font::LIST)
}

fn item(look: Look, template: &Template, is_open: bool) -> El {
    let theme = look.theme;
    let id = template.input.id.clone();
    let curve = look.motion.css_transition(secs::DEFAULT);
    let summary = summary(template);
    let (fill, hover, ink, weight) = if is_open {
        (
            theme.sidebar_accent,
            theme.sidebar_accent,
            theme.sidebar_accent_foreground,
            500.0,
        )
    } else {
        (
            Color::TRANSPARENT,
            pct(theme.sidebar_accent, 0.65),
            theme.sidebar_foreground,
            400.0,
        )
    };
    let words = col()
        .items_stretch()
        .w_full()
        .gap(2.0)
        .child(
            line(&template.input.name)
                .font(font::weight(font::LIST, weight))
                .color(ink)
                .group_color(theme.sidebar_accent_foreground)
                .group_motion(curve, curve)
                .truncate(),
        )
        .child(
            text(summary.clone())
                .font(font::XS)
                .color(theme.muted_foreground)
                .truncate(),
        );
    let button = col()
        .key(format!("template-row-{id}"))
        .role("button")
        .label(template.input.name.clone())
        .description(summary)
        .a11y_selected(is_open)
        .focusable(true)
        .focus_ring(2.0, -2.0, theme.ring)
        .items_stretch()
        // The 1 of a button's border and the 8 of its padding.
        .px(9.0)
        .py(9.0)
        .radius(radius::MD)
        .fill(fill)
        .hover_fill(hover)
        .hover_motion(curve, curve)
        .child(still(words))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| actions::choose(ui, id.clone(), tx));
    col().role("listitem").items_stretch().child(button)
}

/// The template's subject, or else how its text begins.
fn summary(template: &Template) -> String {
    let input = &template.input;
    if !input.subject.is_empty() {
        return input.subject.clone();
    }
    let body: String = collapse(trim(&input.body.text))
        .chars()
        .take(SUMMARY)
        .collect();
    if body.is_empty() {
        "Empty template".to_owned()
    } else {
        body
    }
}

fn footer(look: Look) -> El {
    let quiet = |words: &str| {
        text(words.to_owned())
            .font(font::XS)
            .color(look.theme.muted_foreground)
    };
    row()
        .items_center()
        .gap(6.0)
        .pt(8.0)
        .pb(16.0)
        .pl(16.0)
        .child(quiet("Type"))
        .child(kbd(look, "/"))
        .child(quiet("in a new email"))
}
