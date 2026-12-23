//! The menu of a text field: Rune's own, with what Electron's has besides.

use rune::{
    El, FieldMenuBuildHandler, FieldMenuPickHandler, Key, KeyEvent, Mods, PopupEntry, PopupItem,
    PopupMenu, TextEdit, Tx,
};

const UNDO: &str = "undo";
const REDO: &str = "redo";
const PASTE_PLAIN: &str = "paste-plain";
const DELETE: &str = "delete";
/// Rune's own items.
const CUT: &str = "cut";
const PASTE: &str = "paste";
const SELECT_ALL: &str = "select-all";

/// Pastes without the formatting. The message editor hears this key, and a field without formatting
/// leaves it to the window.
#[must_use]
pub fn plain_paste() -> KeyEvent {
    command('v', true, true)
}

/// Gives `field` the menu. `edit` is the text it shows, or nothing for a secret, which keeps no
/// history.
pub fn field_menu(field: El, edit: Option<&TextEdit>) -> El {
    let (undo, redo) = edit.map_or((0, 0), TextEdit::history_len);
    field.field_menu_handler(
        FieldMenuBuildHandler::any(move |context, menu| {
            let (from, to) = context.selection();
            extended(&menu, undo > 0, redo > 0, from < to)
        }),
        FieldMenuPickHandler::any(|id, _, tx| pick(id, tx)),
    )
}

fn extended(menu: &PopupMenu, can_undo: bool, can_redo: bool, is_selected: bool) -> PopupMenu {
    let mut out = PopupMenu::new();

    for entry in menu.entries() {
        match entry {
            PopupEntry::Item(item) if item.id() == CUT => {
                out = out
                    .item(PopupItem::new(UNDO, "Undo").enabled(can_undo))
                    .item(PopupItem::new(REDO, "Redo").enabled(can_redo))
                    .separator()
                    .item(item.clone());
            }
            PopupEntry::Item(item) if item.id() == PASTE => {
                let can_paste = item.is_enabled();
                out = out
                    .item(item.clone())
                    .item(PopupItem::new(PASTE_PLAIN, "Paste and Match Style").enabled(can_paste))
                    .item(PopupItem::new(DELETE, "Delete").enabled(is_selected && can_paste))
                    .separator()
                    .item(PopupItem::new(SELECT_ALL, "Select All"));
            }
            // Where Rune has one of its own.
            PopupEntry::Item(item) if item.id() == SELECT_ALL => {}
            PopupEntry::Item(item) => out = out.item(item.clone()),
            PopupEntry::Separator => out = out.separator(),
            PopupEntry::Submenu {
                title,
                menu,
                enabled,
            } => out = out.submenu_enabled(title.clone(), menu.clone(), *enabled),
            _ => {}
        }
    }

    out
}

/// The field has the focus by now. A key does what it does when typed, the editor's own rules
/// included.
fn pick(id: &str, tx: &mut Tx) {
    let key = match id {
        UNDO => command('z', false, false),
        REDO => command('z', true, false),
        PASTE_PLAIN => plain_paste(),
        DELETE => KeyEvent {
            key: Key::Delete,
            mods: Mods::default(),
        },
        _ => return,
    };
    tx.send_key(key);
}

fn command(key: char, shift: bool, alt: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Command(key),
        mods: Mods {
            cmd: true,
            shift,
            alt,
            ..Mods::default()
        },
    }
}
