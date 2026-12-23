//! The titlebar's own buttons. They stand in the sidebar's strip, and move to the content column's
//! while the sidebar is hidden. A hidden sidebar is still built, so both sets exist then, and each has
//! keys of its own.

use super::tip::Tip;
use super::toggle_sidebar;
use crate::hotkeys::{self, Command};
use crate::nav::{self, Direction, Page};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_kit::Look;
use kisa_kit::icons::STROKE_SHELL;
use kisa_kit::icons::lucide::{
    ARROW_LEFT, ARROW_RIGHT, PANEL_LEFT_CLOSE, PANEL_LEFT_OPEN, SQUARE_PEN,
};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::toggle::{PressedLook, Toggle};
use rune::{El, Side, Tx};

/// The strip a button stands in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Strip {
    Sidebar,
    Content,
}

impl Strip {
    fn key(self, button: &str) -> String {
        match self {
            Self::Sidebar => format!("sidebar-{button}"),
            Self::Content => format!("titlebar-{button}"),
        }
    }
}

/// The two sidebar toggles, of which one can be seen.
pub const HIDE_SIDEBAR: &str = "hide-sidebar";
pub const SHOW_SIDEBAR: &str = "show-sidebar";

/// Its name says what it will do, which already tells whether the sidebar is there.
pub fn sidebar_toggle(ui: &Ui, look: Look, layer: &mut Vec<El>, strip: Strip) -> El {
    let (key, name, art) = match strip {
        Strip::Sidebar => (HIDE_SIDEBAR, "Hide sidebar", &PANEL_LEFT_CLOSE),
        Strip::Content => (SHOW_SIDEBAR, "Show sidebar", &PANEL_LEFT_OPEN),
    };
    let button = Button::icon_only(key, name, art)
        .icon_stroke(art, STROKE_SHELL)
        .icon_size(16.0)
        .ink(look.theme.muted_foreground)
        .on_press(toggle_sidebar)
        .build(look);
    Tip::new(Side::Bottom, name)
        .command(Command::AppToggleSidebar)
        .on(ui, look, layer, key, button)
}

/// Go back and Go forward between the places visited.
pub fn history(ui: &Ui, look: Look, layer: &mut Vec<El>, strip: Strip) -> [El; 2] {
    [Direction::Back, Direction::Forward].map(|direction| {
        let (key, name, art, command) = match direction {
            Direction::Back => ("back", "Go back", &ARROW_LEFT, Command::AppNavigateBack),
            Direction::Forward => (
                "forward",
                "Go forward",
                &ARROW_RIGHT,
                Command::AppNavigateForward,
            ),
        };
        let key = strip.key(key);
        let button = Button::icon_only(key.as_str(), name, art)
            .icon_stroke(art, STROKE_SHELL)
            .icon_size(16.0)
            .ink(look.theme.muted_foreground)
            .disabled(!nav::can_step(ui, direction))
            .focusable_when_disabled()
            .on_press(move |ui: &mut Ui, tx: &mut Tx| hotkeys::run(ui, MAIN, command, tx))
            .build(look);
        Tip::new(Side::Bottom, name)
            .command(command)
            .on(ui, look, layer, &key, button)
    })
}

/// Opens the new email's page, or leaves it. Beside search it is quiet, like the row's other buttons.
/// In the titlebar it is filled, so that writing stays the plainest thing to do with the sidebar
/// hidden.
pub fn new_email(ui: &Ui, look: Look, layer: &mut Vec<El>, strip: Strip) -> El {
    let theme = look.theme;
    let is_open = nav::page(ui) == Page::Compose;
    let key = strip.key("new-email");
    let toggle = Toggle::new(key.as_str(), "New email", is_open)
        .disabled(!nav::can_compose(ui))
        .focusable_when_disabled()
        .on_toggle(|ui: &mut Ui, tx| nav::toggle_page(ui, Page::Compose, tx))
        .face(|face| face.icon_stroke(&SQUARE_PEN, STROKE_SHELL).icon_size(16.0));
    let toggle = match strip {
        Strip::Sidebar => toggle
            .size(Size::IconLg)
            .face(|face| face.ink(theme.muted_foreground)),
        Strip::Content => toggle
            .variant(Variant::Default)
            .pressed_look(PressedLook::Primary),
    };
    let (label, command) = if is_open {
        ("Close new email", Command::ComposerClose)
    } else {
        ("New email", Command::AppComposeMessage)
    };
    Tip::new(Side::Bottom, label)
        .command(command)
        .on(ui, look, layer, &key, toggle.build(look))
}
