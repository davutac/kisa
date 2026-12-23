//! The popover that sets, changes and removes a link in the text.

use super::letter::{Letter, Place, letter_mut};
use crate::ui::Ui;
use kisa_kit::ui::input::put_text;
use rune::{TextEdit, Tx};

pub(crate) struct LinkEditor {
    pub is_open: bool,
    pub address: TextEdit,
    pub error: Option<&'static str>,
}

impl Default for LinkEditor {
    fn default() -> Self {
        Self {
            is_open: false,
            address: TextEdit::new(""),
            error: None,
        }
    }
}

/// The popover opened. It starts with the address of the link at the caret.
pub(crate) fn opened(letter: &mut Letter) {
    letter.link.error = None;
    let href = letter.body.link_href().unwrap_or_default().to_owned();
    put_text(&mut letter.link.address, href);
}

pub(crate) fn apply(ui: &mut Ui, place: Place, tx: &mut Tx) {
    let letter = letter_mut(ui, place);
    let typed = letter.link.address.text.clone();
    match letter.edit_body(|doc| doc.set_link(&typed)) {
        Ok(()) => close(ui, place, tx),
        Err(error) => letter.link.error = Some(error.message()),
    }
}

pub(crate) fn remove(ui: &mut Ui, place: Place, tx: &mut Tx) {
    letter_mut(ui, place).edit_body(kisa_composer::ComposerDoc::remove_link);
    close(ui, place, tx);
}

fn close(ui: &mut Ui, place: Place, tx: &mut Tx) {
    letter_mut(ui, place).link.is_open = false;
    tx.focus(place.body_key(), false);
    if let Place::Reply(win) = place {
        crate::reply::changed(ui, win, tx);
    }
}
