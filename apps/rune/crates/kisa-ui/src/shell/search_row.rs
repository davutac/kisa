//! The sidebar's top row: the Search button, the unread filter and New email.

use super::buttons::{Strip, new_email};
use super::tip::Tip;
use crate::hotkeys::{self, Command};
use crate::nav::{self, INBOX, is_same_place, place_name};
use crate::search;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_kit::icons::{
    self, STROKE_SHELL, STROKE_SIDEBAR,
    lucide::{LIST_FILTER, SEARCH, X},
};
use kisa_kit::motion::{press_scale, secs};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::toggle::{PressedLook, Toggle};
use kisa_kit::{Look, font};
use rune::{Color, El, Side, Tx, row, text};

/// The Search button, which gets the keyboard back when its results are cleared.
pub const SEARCH_BUTTON: &str = "sidebar-search";

pub fn search_row(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let shows_results = search::shows_results(ui);
    let mut field = row()
        .h(32.0)
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .radius(radius::MD)
        .child(search_button(ui, look, layer, shows_results));
    if shows_results {
        let clear = Button::icon_only("clear-search", "Clear search results", &X)
            .size(Size::IconSm)
            .variant(Variant::Ghost)
            .ink(theme.muted_foreground)
            .on_press(|ui: &mut Ui, tx: &mut Tx| clear(ui, tx))
            .build(look)
            .help(hotkeys::title(
                ui,
                Command::MailboxClearSearch,
                Command::MailboxClearSearch.label(),
            ))
            .mr(2.0);
        field = field.fill(theme.sidebar_accent).child(clear);
    }
    row()
        .w_full()
        .padding(8.0)
        .items_center()
        .gap(4.0)
        .child(field)
        .child(unread_toggle(ui, look, layer))
        .child(new_email(ui, look, layer, Strip::Sidebar))
}

/// Opens the search bar. While the list shows results it names them.
fn search_button(ui: &Ui, look: Look, layer: &mut Vec<El>, shows_results: bool) -> El {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let (label, ink) = if shows_results {
        (query(ui), theme.sidebar_accent_foreground)
    } else {
        (placeholder(ui), theme.muted_foreground)
    };
    let inked = |el: El| {
        el.color(ink)
            .group_color(theme.sidebar_accent_foreground)
            .group_motion(curve, curve)
    };
    let face = row()
        .key(SEARCH_BUTTON)
        .h(32.0)
        .grow(1.0)
        .min_w(0.0)
        .px(9.0)
        .gap(10.0)
        .items_center()
        .radius(radius::MD)
        .fill(Color::TRANSPARENT)
        .hover_group_pointer()
        .hover_fill(theme.pick(theme.sidebar_accent, pct(theme.muted, 0.5)))
        .hover_motion(curve, curve)
        .child(inked(icons::stroke(&SEARCH, 16.0, STROKE_SHELL)))
        .child(
            inked(text(label.clone()).font(font::SM))
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    let name = if shows_results {
        format!("Edit search {label}")
    } else {
        label
    };
    let button = rune_headless::Button::new(press_scale(face, look.motion))
        .label(name)
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            hotkeys::run(ui, MAIN, Command::AppSearchMail, tx);
        })
        .build();
    Tip::new(Side::Bottom, Command::AppSearchMail.label())
        .command(Command::AppSearchMail)
        .on(ui, look, layer, SEARCH_BUTTON, button)
}

fn placeholder(ui: &Ui) -> String {
    let place = ui.main().nav.place();
    if is_same_place(place, &INBOX) {
        "Search all mail".to_owned()
    } else {
        format!("Search {}", place_name(place))
    }
}

/// The query of the results on screen, which the search module names as it shows them.
fn query(ui: &Ui) -> String {
    ui.main().shell.query.clone()
}

/// Ends the search and goes back to its button.
fn clear(ui: &mut Ui, tx: &mut Tx) {
    search::exit(ui, tx);
    tx.focus_when_shown(SEARCH_BUTTON, tx.by_keys());
}

/// Pressed it is filled, so that a filtered mailbox never passes for an empty one.
fn unread_toggle(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let key = "unread-filter";
    let command = Command::AppToggleUnread;
    let is_on = ui.prefs.unread_only();
    let toggle = Toggle::new(key, command.label(), is_on)
        .size(Size::IconLg)
        .pressed_look(PressedLook::Primary)
        .face(|face| {
            face.icon_stroke(&LIST_FILTER, STROKE_SIDEBAR)
                .icon_size(16.0)
                .ink(look.theme.muted_foreground)
        })
        .on_toggle(move |ui: &mut Ui, tx| nav::set_unread_only(ui, !is_on, tx))
        .build(look);
    Tip::new(Side::Bottom, command.label())
        .command(command)
        .on(ui, look, layer, key, toggle)
}
