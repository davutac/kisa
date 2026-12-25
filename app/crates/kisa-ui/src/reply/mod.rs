//! The reply area under a conversation: Reply, Reply all and Forward.
//!
//! It shares its fields, editor, attachments and AI with `compose`. Its state is part of the open
//! conversation, `ui.reader_mut(win).reply`. What was written is a draft of the conversation: it is
//! saved when the area closes, and loaded with the conversation the next time.

#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod send;
mod session;
#[cfg(test)]
mod tests;
mod view;

use crate::compose::letter::{Letter, Message, Place};
use crate::compose::people::{self, Field};
use crate::compose::{clean, create, files};
use crate::hotkeys::Command;
use crate::reader;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{DraftChange, DraftId, DraftKind, MessageId, ReplyAction, ThreadKey};
use kisa_kit::Look;
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::{Cx, El, Tx};
use session::{Copy, Load};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct State {
    pub(crate) is_open: bool,
    /// The conversation's draft. It is blank, of the kind of a new email, while there is none.
    pub(crate) letter: Letter,
    load: Load,
    /// What was asked for before the draft had been read.
    wanted: Option<(MessageId, ReplyAction)>,
    copy: Copy,
}

/// Whether a reply is being written in this window, which gives its keys to the reply.
pub fn is_open(ui: &Ui, win: WindowId) -> bool {
    ui.reader(win).is_some_and(|reader| reader.reply.is_open)
}

/// Whether the conversation has a draft, open or kept, which stands where Reply and Forward were.
pub fn has_draft(ui: &Ui, win: WindowId) -> bool {
    session::has_draft(ui, win)
}

/// Drafts that Undo send is bringing back. The conversation that holds one opens it on arrival,
/// instead of leaving it closed as another window's draft.
#[derive(Default)]
pub(crate) struct ExpectedDrafts(HashSet<DraftId>);

/// The notes for AI of conversations that are closed. They are no part of a draft, and last until the app
/// quits.
#[derive(Default)]
pub(crate) struct KeptNotes {
    closed: HashMap<ThreadKey, create::Kept>,
    /// Drafts that are deleted only because nothing was written in them. Their notes stay.
    tidied: HashSet<DraftId>,
}

/// The notes of accounts that are gone go with them, also in windows that still show a conversation.
pub(crate) fn accounts_changed(ui: &mut Ui) {
    let accounts = &ui.data.accounts;
    ui.reply_notes
        .closed
        .retain(|key, _| accounts.contains(&key.account_id));
    let windows: Vec<WindowId> = ui.windows.iter().map(|window| window.id).collect();
    for win in windows {
        let is_gone = ui
            .reader(win)
            .is_some_and(|reader| !ui.data.accounts.contains(&reader.key().account_id));
        if is_gone {
            ui.reader_mut(win).reply.letter.create = create::Create::default();
        }
    }
}

/// Undo send was pressed for a reply. `undo::held_send` calls it before it asks the engine.
pub(crate) fn expect_draft(ui: &mut Ui, draft_id: DraftId) {
    ui.expected_drafts.0.insert(draft_id);
}

pub(crate) fn is_draft_expected(ui: &Ui, draft_id: &DraftId) -> bool {
    ui.expected_drafts.0.contains(draft_id)
}

/// The draft is back, or will not come.
pub(crate) fn forget_expected_draft(ui: &mut Ui, draft_id: &DraftId) {
    ui.expected_drafts.0.remove(draft_id);
}

/// The conversation is on screen: reads the draft it may have, and opens it.
pub(crate) fn opened(ui: &mut Ui, win: WindowId) {
    session::load(ui, win);
}

/// Answers or forwards a message. A conversation has one draft: one of the same kind goes on, and one
/// of another kind stays as it is, which this says.
pub fn start(ui: &mut Ui, win: WindowId, message_id: MessageId, action: ReplyAction, tx: &mut Tx) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    // A new draft takes the place of a stored one, so whether there is one must be known.
    if reader.reply.load != Load::Loaded && !session::has_draft(ui, win) {
        ui.reader_mut(win).reply.wanted = Some((message_id, action));
        session::load(ui, win);
        return;
    }
    if !session::has_draft(ui, win) {
        session::create(ui, win, message_id, action, tx);
        return;
    }
    let kind = reader.reply.letter.kind();
    if kind == DraftKind::from(action) {
        ui.reader_mut(win).reply.is_open = true;
        tx.focus(Place::Reply(win).body_key(), true);
        return;
    }
    let kind = match kind {
        DraftKind::Forward => "forward",
        DraftKind::ReplyAll => "reply all",
        DraftKind::New | DraftKind::Reply => "reply",
    };
    let message = format!("A {kind} draft is already in progress");
    ui.toast(win, Toast::new(ToastKind::Info, message), tx);
}

/// The conversation is about to close, move to its own window or give way to another. Saves the draft.
/// The state is gone when the answer comes, so a failure is reported by `ui.show_error`.
pub(crate) fn closing(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    session::keep_notes(ui, win);
    session::settle(ui, win, tx);
}

/// Something in the form changed.
pub(crate) fn changed(ui: &mut Ui, win: WindowId, _tx: &mut Tx) {
    session::changed(ui, win);
}

/// A draft changed, here or in another window. If it belongs to the open conversation, shows it; if
/// [`is_draft_expected`], opens the area with it. The attachment references inside are this window's.
pub(crate) fn draft_changed(ui: &mut Ui, win: WindowId, change: &DraftChange, tx: &mut Tx) {
    session::heard(ui, win, change, tx);
}

/// The reply area, at the end of `reader::view`.
pub fn view(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    view::view(ui, win, look, cx, layer)
}

/// Closes the area and keeps the draft.
pub(crate) fn close(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    session::settle(ui, win, tx);
    ui.reader_mut(win).reply.is_open = false;
    reader::focus_selected(ui, win, tx);
}

/// Deletes the draft after asking.
pub(crate) fn discard(ui: &mut Ui, win: WindowId) {
    let question = Question::new("Discard this draft?")
        .description("This draft will be permanently deleted.")
        .confirm_label("Discard")
        .cancel_label("Keep draft")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| {
            if yes {
                session::discard(ui, win);
            }
        });
    ui.window_mut(win).confirms.ask(question);
}

/// The `ThreadComposer…` commands. Sending goes through `undo::held_send::send` when the setting has a
/// delay; its draft must be saved first.
pub(crate) fn enabled(ui: &Ui, win: WindowId, command: Command) -> bool {
    use Command as C;
    let Some(state) = ui.reader(win).map(|reader| &reader.reply) else {
        return false;
    };
    if !state.is_open || !session::has_draft(ui, win) {
        return false;
    }
    let message = Message::Reply(win);
    match command {
        // The panel's own Mod+Enter arrives here, wherever the caret is.
        C::ThreadComposerSend if create::is_asking(ui, message) => create::can_create(ui, message),
        C::ThreadComposerSend => send::can_send(ui, win, true),
        C::ThreadComposerCreateReply => create::can_ask(ui, message),
        C::ThreadComposerClean => clean::can_clean(ui, message),
        C::ThreadComposerClose => create::is_asking(ui, message) || !state.letter.is_busy(),
        C::ThreadComposerAttach
        | C::ThreadComposerFocusTo
        | C::ThreadComposerFocusCc
        | C::ThreadComposerFocusBcc
        | C::ThreadComposerFocusMessage => files::can_edit(ui, message),
        _ => !state.letter.is_busy(),
    }
}

pub(crate) fn run(ui: &mut Ui, win: WindowId, command: Command, tx: &mut Tx) {
    use Command as C;
    let place = Place::Reply(win);
    let message = Message::Reply(win);
    match command {
        C::ThreadComposerSend if create::is_asking(ui, message) => create::create(ui, message),
        C::ThreadComposerSend => send::send(ui, win, tx),
        C::ThreadComposerAttach => files::pick(ui, message, tx),
        C::ThreadComposerCreateReply => {
            create::toggle(ui, message, tx);
        }
        C::ThreadComposerClean => clean::clean(ui, message),
        C::ThreadComposerClose if create::is_asking(ui, message) => {
            create::close(ui, message, tx);
        }
        C::ThreadComposerClose => close(ui, win, tx),
        C::ThreadComposerDiscard => discard(ui, win),
        C::ThreadComposerFocusTo => people::focus(ui, place, Field::To, tx),
        C::ThreadComposerFocusCc => people::focus(ui, place, Field::Cc, tx),
        C::ThreadComposerFocusBcc => people::focus(ui, place, Field::Bcc, tx),
        C::ThreadComposerFocusMessage => tx.focus(place.body_key(), true),
        _ => {}
    }
}
