//! What the user does with labels: the picker on conversations, the badges, and the dialog that
//! creates or edits one. The catalog itself is `data::labels`; putting a label on is
//! `mailbox::actions`.
//!
//! - [`badge`], [`badges`]: a label as it is drawn everywhere
//! - [`conversation_row`]: the open conversation's labels with their picker and Categorize with AI
//! - [`selection_picker`]: the selection bar's button and menu
//! - [`open_picker`]: what the Manage labels commands do
//! - [`open_dialog`], [`ask_to_delete`]: creating, editing and deleting

mod badge;
mod badges;
mod categorize;
mod conversation_row;
mod delete;
mod dialog;
mod picker;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
#[cfg(test)]
mod tests;

pub use badge::Badge;
pub use badges::{Badges, badges};
pub use categorize::{Model, can_categorize, categorize, model};
pub use conversation_row::conversation_row;
pub use delete::{ask_to_delete, deleting};
pub(crate) use dialog::dialog;
pub use picker::{
    CONVERSATION_PICKER, SELECTION_PICKER, conversation_picker, open_picker, selection_picker,
};

use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AccountId, Label, LabelId, ThreadKey};
use rune::Tx;

/// The dialog, the open picker and what the badges show, for one window. The dialog may open over
/// Settings.
#[derive(Default)]
pub struct State {
    pub(crate) dialog: Option<Dialog>,
    form: dialog::Form,
    picker: picker::Picker,
    /// The badge under the pointer or with the focus, which shows its Remove button.
    active_badge: Option<String>,
    categorizing: Option<ThreadKey>,
    deleting: Option<(AccountId, LabelId)>,
}

impl State {
    /// Whether the dialog is open, which pauses every shortcut.
    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }
}

type Saved = Box<dyn FnOnce(&mut Ui, &Label, &mut Tx)>;

/// What the dialog is for.
pub struct Request {
    pub account_id: AccountId,
    /// The label to edit, or `None` to create one.
    pub label: Option<Label>,
    /// What to do with the label once it is saved, such as putting it on a conversation.
    pub on_saved: Option<Saved>,
}

pub(crate) struct Dialog {
    pub request: Request,
}

/// Creates or edits a label. Saving updates `data::labels` before `on_saved` runs.
pub fn open_dialog(ui: &mut Ui, win: WindowId, request: Request, tx: &mut Tx) {
    dialog::open(ui, win, request, None, tx);
}
