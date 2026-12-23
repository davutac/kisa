//! The page: the list beside a card with the form, or with what stands in its place.

use super::{actions, editor, enabled, sidebar, variables};
use crate::hotkeys::{self, Command};
use crate::shell::page_titlebar;
use crate::ui::Ui;
use kisa_kit::icons::lucide::{FILE_TEXT, PLUS, SAVE};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::empty::Empty;
use kisa_kit::ui::kbd::kbd;
use kisa_kit::{Look, font};
use rune::{Cx, El, LiveRegion, Tx, col, icon, row, text};

pub fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let templates = &ui.data.templates;
    let has_list = templates.is_loading() || !templates.all().is_empty();
    let content = if ui.main().templates.open.is_some() {
        editor::view(ui, look, cx, layer)
    } else {
        placeholder(ui, look)
    };
    let card = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_stretch()
        .mt(4.0)
        .mx(16.0)
        .mb(16.0)
        .radius(radius::XL)
        .border(1.0, theme.border)
        .padding(1.0)
        .clip_rounded(radius::XL)
        .fill(theme.card)
        .child(content);
    variables::dialog(ui, look, layer);
    row()
        .role("region")
        .label("Templates")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_stretch()
        .children(has_list.then(|| sidebar::view(ui, look)))
        .child(card)
}

fn placeholder(ui: &Ui, look: Look) -> El {
    let templates = &ui.data.templates;
    if templates.is_loading() {
        return col().grow(1.0);
    }
    if !templates.all().is_empty() {
        return Empty::new("Select a template")
            .description("Choose a template to edit or create a new one.")
            .icon(&FILE_TEXT)
            .build(look);
    }
    let mut create = Button::new("templates-create")
        .label("New template")
        .variant(Variant::Secondary)
        .px(8.0)
        .icon(&PLUS)
        .on_press(|ui: &mut Ui, tx: &mut Tx| actions::create(ui, tx));
    for hint in hotkeys::hint(ui, Command::TemplatesNew) {
        create = create.end(kbd(look, hint).ml(8.0).a11y_hidden());
    }
    let theme = look.theme;
    let words = |words: &str| {
        text(words.to_owned())
            .font(font::XS_RELAXED)
            .color(theme.muted_foreground)
    };
    let tile = col()
        .size(32.0, 32.0)
        .mb(8.0)
        .radius(radius::MD)
        .center()
        .fill(theme.muted)
        .child(icon(&FILE_TEXT, 16.0).color(theme.foreground));
    let how = row()
        .items_center()
        .gap(3.0)
        .child(words("Save a message here, then type"))
        .child(kbd(look, "/"))
        .child(words("in a new email to insert it."));
    let head = col()
        .items_center()
        .gap(4.0)
        .child(tile)
        .child(
            text("No templates yet")
                .font(font::tight(font::medium(font::SM)))
                .color(theme.foreground),
        )
        .child(how);
    col()
        .grow(1.0)
        .center()
        .gap(16.0)
        .padding(24.0)
        .child(head)
        .child(create.build(look))
}

/// "Templates", then New, whether there is something to save, and Save.
pub fn titlebar(ui: &Ui, look: Look, _cx: &mut Cx<Ui>, _layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let state = &ui.main().templates;
    let new = Command::TemplatesNew;
    let create = Button::icon_only("templates-new", new.label(), &PLUS)
        .ink(theme.muted_foreground)
        .on_press(|ui: &mut Ui, tx: &mut Tx| actions::create(ui, tx))
        .build(look);
    let mut actions = vec![hotkeys::help(ui, create, new.label(), new, None)];
    if state.open.is_some() {
        actions.extend(status(ui).map(|status| {
            text(status)
                .font(font::XS)
                .color(theme.muted_foreground)
                .px(6.0)
                .live_region(LiveRegion::Polite)
        }));
        actions.push(save(ui, look));
    }
    page_titlebar(look, "Templates", actions)
}

fn status(ui: &Ui) -> Option<&'static str> {
    let state = &ui.main().templates;
    match (state.is_saving, state.is_new()) {
        (true, true) => Some("Adding…"),
        (true, false) => Some("Saving…"),
        // A resting Save already says there is nothing to save, and a new template's Add says that it
        // is not saved yet.
        (false, false) if state.is_dirty() => Some("Unsaved changes"),
        (false, _) => None,
    }
}

/// Filled while there is something to save. At rest it is not the loudest thing on screen.
fn save(ui: &Ui, look: Look) -> El {
    let theme = look.theme;
    let state = &ui.main().templates;
    let command = Command::TemplatesSave;
    let is_enabled = enabled(ui, command);
    let (variant, ink) = if is_enabled {
        (Variant::Default, theme.primary_foreground)
    } else {
        (Variant::Secondary, theme.secondary_foreground)
    };
    let mut button = Button::new("templates-save")
        .label(if state.is_new() { "Add" } else { "Save" })
        .variant(variant)
        .px(10.0)
        .disabled(!is_enabled)
        .on_press(|ui: &mut Ui, tx: &mut Tx| actions::save(ui, tx));
    button = if state.is_saving {
        button.start(spinner(look, 14.0).color(ink))
    } else {
        button.icon(&SAVE)
    };
    // It shows all its keys, so it needs no tooltip.
    let keys = hotkeys::hint(ui, command);
    let spoken = keys.join(" ");
    let caps = keys.into_iter().map(|key| kbd(look, key));
    let mut caps = row().ml(8.0).gap(2.0).children(caps).a11y_hidden();
    if is_enabled {
        caps = caps.fill(pct(ink, 0.15));
    }
    button.end(caps).build(look).shortcut_hint(spoken)
}
