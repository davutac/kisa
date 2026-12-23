//! The Templates page and the menu that a slash opens in an editor. The templates themselves are
//! `data::templates`.
//!
//! - [`form`]: the template in the form, and whether it has changes
//! - [`actions`]: choosing, creating, saving and deleting one, and letting go of changes
//! - [`view`](mod@view), [`sidebar`], [`editor`], [`variables`] draw it
//! - [`slash`]: the menu, for `compose`
//!
//! A changed template is kept until the user saves it or says that it may go. Everything that would
//! put something else in its place goes through [`actions::let_go`].

mod actions;
mod editor;
mod form;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod sidebar;
mod slash;
#[cfg(all(test, feature = "scenes"))]
mod tests;
mod variables;
mod view;

pub use slash::{Filled, SlashEditor, SlashMenu, slash_menu};
pub use view::{titlebar, view};

use crate::compose::letter::{Letter, Place};
use crate::compose::people::{self, Field};
use crate::hotkeys::Command;
use crate::nav::{self, Page};
use crate::ui::Ui;
use kisa_composer::SubjectDoc;
use kisa_contracts::TemplateChange;
use kisa_kit::scroll_fade::EdgeFades;
use kisa_kit::ui::scroll_area::ScrollBar;
use rune::{TextEdit, Tx};

pub struct State {
    /// The template in the form, if there is one. The fields below hold what the form shows of it.
    open: Option<form::Open>,
    /// From, the recipients and the body.
    pub(crate) letter: Letter,
    name: TextEdit,
    name_error: Option<&'static str>,
    subject: SubjectDoc,
    is_saving: bool,
    /// The search over the list.
    query: TextEdit,
    bar: ScrollBar,
    fades: EdgeFades,
    variables: variables::Picker,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: None,
            letter: Letter::default(),
            name: TextEdit::new(""),
            name_error: None,
            subject: SubjectDoc::new(""),
            is_saving: false,
            query: TextEdit::new(""),
            bar: ScrollBar::default(),
            fades: EdgeFades::default(),
            variables: variables::Picker::default(),
        }
    }
}

impl State {
    /// The variable picker lies over the page and has the keyboard.
    pub(crate) fn is_picking(&self) -> bool {
        self.variables.is_open()
    }
}

/// The page is on screen. No template is open until the user chooses one.
pub(crate) fn opened(_ui: &mut Ui, _tx: &mut Tx) {}

/// The page has gone, after [`prepare_to_leave`] let it.
pub(crate) fn closed(ui: &mut Ui, _tx: &mut Tx) {
    ui.main_mut().templates = State::default();
}

/// Asks whether the page may go, and answers through `then`: at once if it is another page or has no
/// changes, or else once the user has said whether they may be lost.
pub(crate) fn prepare_to_leave(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + 'static,
) {
    if nav::page(ui) == Page::Templates {
        actions::let_go(ui, tx, then);
    } else {
        then(ui, true, tx);
    }
}

/// A template was saved or deleted, here or by another window. `data::templates` has it already; an
/// open form without changes follows it.
pub(crate) fn template_changed(ui: &mut Ui, _change: &TemplateChange, _tx: &mut Tx) {
    actions::follow(ui);
}

/// The `Templates…` commands.
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    let state = &ui.main().templates;
    match command {
        Command::TemplatesNext | Command::TemplatesPrevious => actions::found(ui).next().is_some(),
        Command::TemplatesSave => !state.is_saving && state.is_dirty(),
        Command::TemplatesDelete => actions::can_delete(ui),
        Command::TemplatesFocusTo
        | Command::TemplatesFocusCc
        | Command::TemplatesFocusBcc
        | Command::TemplatesFocusSubject
        | Command::TemplatesFocusMessage => state.open.is_some(),
        _ => true,
    }
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    match command {
        Command::TemplatesNew => actions::create(ui, tx),
        Command::TemplatesFocusSearch => sidebar::focus_search(ui, tx),
        Command::TemplatesNext => actions::step(ui, 1, tx),
        Command::TemplatesPrevious => actions::step(ui, -1, tx),
        Command::TemplatesSave => actions::save(ui, tx),
        Command::TemplatesDelete => actions::ask_to_delete(ui),
        Command::TemplatesFocusTo => people::focus(ui, Place::Template, Field::To, tx),
        Command::TemplatesFocusCc => people::focus(ui, Place::Template, Field::Cc, tx),
        Command::TemplatesFocusBcc => people::focus(ui, Place::Template, Field::Bcc, tx),
        Command::TemplatesFocusSubject => tx.focus(editor::SUBJECT, true),
        Command::TemplatesFocusMessage => tx.focus(Place::Template.body_key(), true),
        _ => {}
    }
}
