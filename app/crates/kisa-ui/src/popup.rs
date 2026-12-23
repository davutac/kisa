//! The menus that open at the pointer, on systems where Rune has no menus of the system's for them:
//! a text field's, and the one of selected text. They are asked for as on the others, and drawn
//! here as Kisa's own.

use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_kit::Look;
use kisa_kit::ui::menu::{Entry, Menu, MenuItem, MenuState, MenuWidth};
use rune::{El, PopupEntry, PopupMenu, PopupMenuRequest, Tx};

/// A menu that waits for an answer.
pub(crate) struct Popup {
    request: PopupMenuRequest,
    menu: MenuState,
}

/// Rune's hook. Rune closes the last one before it asks for another.
pub(crate) fn on_popup_menu(ui: &mut Ui, request: PopupMenuRequest, tx: &mut Tx) {
    let win = ui.windows.of(tx);
    let mut menu = MenuState::default();
    menu.open();
    ui.window_mut(win).popup = Some(Popup { request, menu });
}

/// Over everything else in the window.
pub(crate) fn build(ui: &Ui, win: WindowId, look: Look, layer: &mut Vec<El>) {
    let Some(popup) = ui.window(win).and_then(|window| window.popup.as_ref()) else {
        return;
    };

    // Rune closes one by itself when what it belongs to goes away.
    if !popup.request.is_open() || !popup.menu.is_open() {
        return;
    }

    let at = popup.request.point();

    Menu::new("popup")
        .width(MenuWidth::Fit)
        .entries(entries(popup.request.menu(), ""))
        .build_at(
            look,
            (at.x, at.y),
            &popup.menu,
            move |ui: &mut Ui| {
                &mut ui
                    .window_mut(win)
                    .popup
                    .as_mut()
                    .unwrap_or_else(|| unreachable!("the menu is gone"))
                    .menu
            },
            |tx| tx.resolve_popup_menu(None),
            layer,
        );
}

fn entries(menu: &PopupMenu, path: &str) -> Vec<Entry<Ui>> {
    let mut entries = Vec::new();

    for (index, entry) in menu.entries().iter().enumerate() {
        match entry {
            PopupEntry::Item(item) => {
                let id = item.id().to_owned();
                let row = if item.is_checked() {
                    MenuItem::check(&id, item.title(), true).closes(true)
                } else {
                    MenuItem::new(&id, item.title())
                };
                entries.push(
                    row.disabled(!item.is_enabled())
                        .on_select(move |_: &mut Ui, tx: &mut Tx| tx.resolve_popup_menu(Some(&id)))
                        .into(),
                );
            }
            PopupEntry::Separator => entries.push(Entry::Separator),
            PopupEntry::Submenu {
                title,
                menu,
                enabled,
            } => {
                let path = format!("{path}{index}/");
                let inside = self::entries(menu, &path);
                entries.push(
                    MenuItem::submenu(path, title.as_str(), inside)
                        .disabled(!*enabled)
                        .into(),
                );
            }
            _ => {}
        }
    }

    entries
}
