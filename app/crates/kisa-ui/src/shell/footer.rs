//! The sidebar's last row: Settings, Templates, the update button and Add account.

use super::tip::Tip;
use super::update_button::update_button;
use crate::hotkeys::{self, Command};
use crate::nav::{self, Page};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_kit::Look;
use kisa_kit::icons::{
    STROKE_SIDEBAR,
    lucide::{FILES, PLUS, SETTINGS},
};
use kisa_kit::ui::button::{Button, Size};
use kisa_kit::ui::toggle::Toggle;
use rune::{El, Icon, Side, Tx, el, row};

pub fn footer(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    row()
        .w_full()
        .padding(8.0)
        .gap(4.0)
        .items_center()
        .child(button(ui, look, layer, &SETTINGS, Command::AppOpenSettings))
        .child(templates(ui, look, layer))
        .child(el().grow(1.0))
        .children(update_button(ui, look, layer))
        .child(button(ui, look, layer, &PLUS, Command::AppAddAccount))
}

fn button(ui: &Ui, look: Look, layer: &mut Vec<El>, art: &'static Icon, command: Command) -> El {
    let key = format!("footer-{}", command.id());
    let button = Button::icon_only(key.as_str(), command.label(), art)
        .size(Size::IconLg)
        .icon_stroke(art, STROKE_SIDEBAR)
        .icon_size(16.0)
        .ink(look.theme.muted_foreground)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| hotkeys::run(ui, MAIN, command, tx))
        .build(look);
    Tip::new(Side::Top, command.label())
        .command(command)
        .on(ui, look, layer, &key, button)
}

fn templates(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let key = "footer-templates";
    let command = Command::AppOpenTemplates;
    let toggle = Toggle::new(key, command.label(), nav::page(ui) == Page::Templates)
        .size(Size::IconLg)
        .face(|face| {
            face.icon_stroke(&FILES, STROKE_SIDEBAR)
                .icon_size(16.0)
                .ink(look.theme.muted_foreground)
        })
        .on_toggle(|ui: &mut Ui, tx| nav::toggle_page(ui, Page::Templates, tx))
        .build(look);
    Tip::new(Side::Top, command.label())
        .command(command)
        .on(ui, look, layer, key, toggle)
}
