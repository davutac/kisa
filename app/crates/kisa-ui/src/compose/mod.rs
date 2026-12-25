//! Writing a new email: the New email page, and a scheduled email while it is edited.
//!
//! There is one form at a time, and a page shows it: Compose, or Scheduled while one of its emails is
//! open. The fields, the editor and the attachments are shared with `reply`.
//!
//! ## Leaving
//!
//! A page change must never lose what was written. `nav` asks `prepare_to_leave` before it leaves,
//! and goes nowhere until that lets it.

pub(crate) mod actions;
pub(crate) mod ai_button;
pub(crate) mod ai_model;
pub(crate) mod clean;
pub(crate) mod create;
mod create_panel;
mod date_names;
pub(crate) mod drafts;
pub(crate) mod drop;
pub(crate) mod editor;
pub(crate) mod fields;
pub(crate) mod files;
pub(crate) mod form;
mod from;
mod leave;
pub(crate) mod letter;
pub(crate) mod link;
pub(crate) mod people;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod schedule;
mod schedule_menu;
pub(crate) mod scheduled;
pub(crate) mod send;
mod signature;
mod stash;
mod stash_picker;
#[cfg(test)]
mod tests;
mod titlebar;
mod toolbar;
mod tray;
mod version_strip;
pub(crate) mod versions;

use crate::hotkeys::{Command, USE_ACCOUNT};
use crate::nav::{self, Page};
use crate::templates::Filled;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AccountId, DraftChange, DraftInput, DraftKind, ScheduledEditSession, ScheduledKey,
};
use kisa_kit::Look;
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use letter::{Letter, Message, Place, signature_for};
use people::Field;
use rune::{Cx, El, Tx};

#[derive(Default)]
pub struct State {
    pub(crate) letter: Letter,
    /// The scheduled email being edited, if the form holds one.
    scheduled: Option<scheduled::Editing>,
    /// A draft waiting to be put into the form: one that Undo brought back.
    pub(crate) reopened: Option<DraftInput>,
    stash: stash::Stash,
    pub(crate) drafts: drafts::Queue,
    delivery: schedule::Delivery,
    /// Who waits for the draft to be saved to leave the page.
    leaving: Vec<leave::Then>,
}

/// The scheduled email being edited.
pub fn scheduled_item(ui: &Ui) -> Option<&ScheduledKey> {
    let editing = ui.main().compose.scheduled.as_ref();
    editing.map(|editing| &editing.item.key)
}

/// Puts a message back that Undo took off the line, or that could not be sent, and shows it.
pub(crate) fn reopen(ui: &mut Ui, draft: DraftInput, tx: &mut Tx) {
    ui.main_mut().compose.reopened = Some(draft);
    if nav::page(ui) == Page::Compose {
        put_reopened(ui, tx);
    } else {
        nav::toggle_page(ui, Page::Compose, tx);
    }
}

/// The New email page is on screen: starts a blank email, or the one that was put back.
pub(crate) fn opened(ui: &mut Ui, tx: &mut Tx) {
    stash::load(ui);
    start_blank(ui, tx);
    if ui.main().compose.reopened.is_some() {
        put_reopened(ui, tx);
    }
}

/// Starts a blank email from the scope's account, or the only one. With several the user picks.
fn start_blank(ui: &mut Ui, tx: &mut Tx) {
    let in_scope = ui.main().nav.account().cloned();
    let connected = in_scope.filter(|account_id| ui.data.accounts.contains(account_id));
    let account_id = connected.or_else(|| match ui.data.accounts.all() {
        [only] => Some(only.account_id.clone()),
        _ => None,
    });
    let blank = blank_letter(ui, account_id);
    put_letter(ui, blank);
    people::focus(ui, Place::New, Field::To, tx);
}

fn blank_letter(ui: &Ui, account_id: Option<AccountId>) -> Letter {
    let signature = account_id
        .as_ref()
        .map(|account_id| ui.data.account_settings.of(account_id).email_signature)
        .unwrap_or_default();
    Letter::blank(account_id, &signature)
}

/// Puts another letter into the form. A time picked for the one before does not carry over.
fn put_letter(ui: &mut Ui, letter: Letter) {
    let compose = &mut ui.main_mut().compose;
    compose.letter = letter;
    compose.delivery = schedule::Delivery::default();
}

/// Focuses the first field that is still blank, or the text.
fn focus_resumed(ui: &mut Ui, tx: &mut Tx) {
    let letter = &ui.main().compose.letter;
    if letter.to.addresses.is_empty() {
        people::focus(ui, Place::New, Field::To, tx);
    } else if letter.has_blank_subject() {
        tx.focus(Place::New.key("subject"), true);
    } else {
        tx.focus(Place::New.body_key(), true);
    }
}

/// Takes `State::reopened`. An empty form shows it. A form with something in it, or at work, keeps
/// that: the draft is in the stash, and this says so.
fn put_reopened(ui: &mut Ui, tx: &mut Tx) {
    let Some(draft) = ui.main_mut().compose.reopened.take() else {
        return;
    };
    people::commit_all(ui, Place::New, false, tx);
    let letter = &ui.main().compose.letter;
    if letter.id == draft.id {
        return;
    }
    if letter.is_empty() && !letter.is_busy() && !letter.create.has_unused_notes() {
        stash::forget_stored(ui);
        stash::show(ui, draft, tx);
        return;
    }
    // The engine shows it to the list by itself once it holds it no longer.
    let message = "Sending undone. The email is in Stash.";
    ui.toast(MAIN, Toast::new(ToastKind::Info, message), tx);
}

/// Opens a scheduled email in the form, on the Scheduled page. It stays queued as it is until it is
/// saved here.
pub fn open_scheduled(ui: &mut Ui, session: ScheduledEditSession, tx: &mut Tx) {
    scheduled::open(ui, session);
    focus_resumed(ui, tx);
}

/// Asks whether the page with the form may go, and answers through `then`, at once or later.
///
/// True at once if nothing is being written, or if the form let go of it itself: sent, discarded or
/// closed. A new email with something in it is saved to the stash first ("Draft stashed"); if that
/// fails, or a send is under way, the answer is false and the page stays. For a scheduled email with
/// changes, and for notes that AI has written nothing from, it asks the user.
pub(crate) fn prepare_to_leave(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    if ui.main().compose.letter.is_busy() {
        // It stays anyway, or is leaving already.
        leave::prepare(ui, tx, Box::new(then));
        return;
    }
    leave::let_go_of_notes(ui, tx, move |ui, yes, tx| {
        if yes {
            leave::prepare(ui, tx, Box::new(then));
        } else {
            then(ui, false, tx);
        }
    });
}

/// The app is about to quit. Neither a draft that cannot be saved nor AI at work keeps it open, but the
/// user's wish to keep their notes or their changes to a scheduled email does.
pub(crate) fn prepare_to_quit(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    if ui.main().compose.scheduled.is_some() {
        if ui.main().compose.letter.work.is_some() {
            // What was changed is on its way to the engine.
            then(ui, true, tx);
        } else {
            scheduled::let_go_of_changes(ui, tx, then);
        }
        return;
    }
    leave::let_go_of_notes(ui, tx, move |ui, yes, tx| {
        if yes {
            // Else the draft would not be saved.
            ui.main_mut().compose.letter.versions.stop_waiting();
            leave::prepare(ui, tx, Box::new(move |ui, _, tx| then(ui, true, tx)));
        } else {
            then(ui, false, tx);
        }
    });
}

/// The page with the form has gone. Drops the form.
pub(crate) fn closed(ui: &mut Ui, tx: &mut Tx) {
    // The field with the keyboard goes away. Left to itself, Rune would pass it to a neighbour, with a
    // ring around it.
    tx.blur();
    clear(ui);
    ui.main_mut().compose.stash.is_open = false;
}

fn clear(ui: &mut Ui) {
    put_letter(ui, Letter::default());
    ui.main_mut().compose.scheduled = None;
}

/// The form is done with what it held: sent, scheduled or discarded. Nothing is left to save.
fn finish(ui: &mut Ui, tx: &mut Tx) {
    clear(ui);
    // A scheduled email gives way to its page's list.
    if nav::page(ui) == Page::Compose {
        nav::close_page(ui, tx);
    }
}

/// The user changed something other than the text.
fn edited(ui: &mut Ui, message: Message, tx: &mut Tx) {
    if let Message::Reply(win) = message {
        crate::reply::changed(ui, win, tx);
    }
}

/// A draft changed, here or in another window: updates the stash.
pub(crate) fn draft_changed(ui: &mut Ui, change: &DraftChange, _tx: &mut Tx) {
    stash::changed(ui, change);
}

/// Accounts were connected or disconnected. A From account that is gone reads as none until the user
/// picks another: a message must not change its sender by itself. If no account is left the page goes
/// right after this, so what was written is saved now.
pub(crate) fn accounts_changed(ui: &mut Ui, tx: &mut Tx) {
    if ui.data.accounts.is_empty() {
        if ui.main().compose.scheduled.is_none() {
            leave::save_at_once(ui, tx);
        }
        return;
    }
    let is_gone = scheduled_item(ui).is_some_and(|key| !ui.data.accounts.contains(&key.account_id));
    if is_gone {
        // Its scheduled mail went with it.
        clear(ui);
    }
    if nav::page(ui) == Page::Compose {
        stash::load(ui);
    }
}

/// Chooses the sender, and its signature unless the user took the signature out.
pub(crate) fn select_account(ui: &mut Ui, account_id: AccountId) {
    let settings = ui.data.account_settings.of(&account_id);
    let letter = &mut ui.main_mut().compose.letter;
    if letter.account_id.as_ref() == Some(&account_id) {
        return;
    }
    if !letter.signature_removed {
        letter.signature = signature_for(&account_id, &settings.email_signature, DraftKind::New);
    }
    letter.account_id = Some(account_id);
}

/// Puts a filled template in the place of what the form holds. Attached files stay.
fn apply_template(ui: &mut Ui, filled: Filled, tx: &mut Tx) {
    // A scheduled email stays with the account that it is queued for.
    if let Some(account_id) = filled.account_id
        && scheduled_item(ui).is_none()
    {
        select_account(ui, account_id);
    }
    let letter = &mut ui.main_mut().compose.letter;
    letter.versions.reset();
    letter.put_body(&filled.body.html);
    letter.files.detach_missing(&letter.body);
    letter.put_subject(&filled.subject);
    people::replace(letter, filled.to, filled.cc, filled.bcc);
    tx.focus(Place::New.body_key(), false);
}

/// The New email page. `scheduled::view` shows the same form while [`scheduled_item`] is set.
pub fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    form::view(ui, look, cx, layer)
}

/// What stands in the middle of the titlebar over the form: its title and From.
pub fn titlebar(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    titlebar::view(ui, look, cx, layer)
}

/// Throws the email in the form away, after asking if there is something in it.
fn discard(ui: &mut Ui, tx: &mut Tx) {
    if scheduled_item(ui).is_some() {
        scheduled::discard(ui);
        return;
    }
    people::commit_all(ui, Place::New, false, tx);
    let letter = &ui.main().compose.letter;
    if letter.is_empty() && !letter.create.has_unused_notes() {
        discard_now(ui, tx);
        return;
    }
    let question = Question::new("Discard this email?")
        .description("This email will not be kept in Stash.")
        .confirm_label("Discard")
        .cancel_label("Keep editing")
        .destructive()
        .on_answer(|ui: &mut Ui, yes, tx| {
            if yes && !ui.main().compose.letter.is_busy() {
                discard_now(ui, tx);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

fn discard_now(ui: &mut Ui, tx: &mut Tx) {
    stash::forget_stored(ui);
    finish(ui, tx);
}

/// Escape: a scheduled email gives way to its list, a new one to the page it was opened over.
fn close(ui: &mut Ui, tx: &mut Tx) {
    if scheduled_item(ui).is_none() {
        nav::close_page(ui, tx);
        return;
    }
    prepare_to_leave(ui, tx, |ui, may_leave, _| {
        if may_leave {
            clear(ui);
        }
    });
}

/// The `Composer…` commands. Sending goes through `undo::held_send::send` when the setting has a
/// delay; its draft must be saved first. Every way out ends in `nav::close_page`.
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    use Command as C;
    let compose = &ui.main().compose;
    let is_scheduled = compose.scheduled.is_some();
    match command {
        // The panel's own Mod+Enter arrives here, wherever the caret is.
        C::ComposerSend if create::is_asking(ui, Message::New) => {
            create::can_create(ui, Message::New)
        }
        C::ComposerSchedule if create::is_asking(ui, Message::New) => false,
        C::ComposerSend | C::ComposerSchedule => send::can_send(ui, true),
        C::ComposerClearSchedule => {
            !is_scheduled && compose.delivery.picked.is_some() && !compose.letter.is_busy()
        }
        C::ComposerCreateEmail => create::can_ask(ui, Message::New),
        C::ComposerClean => clean::can_clean(ui, Message::New),
        C::ComposerStash if is_scheduled => scheduled::can_save(ui),
        C::ComposerStash => {
            stash::can_stash(ui)
                && (!compose.letter.is_empty() || stash::available(ui).next().is_some())
        }
        C::ComposerOpenStash => stash::can_stash(ui) && stash::available(ui).next().is_some(),
        C::ComposerClose if create::is_asking(ui, Message::New) => true,
        C::ComposerClose | C::ComposerDiscard => !compose.letter.is_busy(),
        C::ComposerAttach
        | C::ComposerFocusTo
        | C::ComposerFocusCc
        | C::ComposerFocusBcc
        | C::ComposerFocusSubject
        | C::ComposerFocusMessage => files::can_edit(ui, Message::New),
        command => {
            !is_scheduled
                && files::can_edit(ui, Message::New)
                && account_of(command).is_some_and(|at| at < ui.data.accounts.all().len())
        }
    }
}

/// Which account in the user's order a numbered command chooses.
fn account_of(command: Command) -> Option<usize> {
    USE_ACCOUNT.iter().position(|numbered| *numbered == command)
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    use Command as C;
    match command {
        C::ComposerSend if create::is_asking(ui, Message::New) => {
            create::create(ui, Message::New);
        }
        C::ComposerSend => send::deliver(ui, tx),
        // Without a time this asks for one first.
        C::ComposerSchedule if ui.main().compose.delivery.picked.is_none() => {
            ui.main_mut().compose.delivery.menu.open();
        }
        C::ComposerSchedule => send::deliver(ui, tx),
        C::ComposerClearSchedule => schedule::clear(ui, tx),
        C::ComposerAttach => files::pick(ui, Message::New, tx),
        C::ComposerCreateEmail => create::toggle(ui, Message::New, tx),
        C::ComposerClean => clean::clean(ui, Message::New),
        C::ComposerStash if scheduled_item(ui).is_some() => scheduled::save(ui, tx),
        C::ComposerStash => stash::stash(ui, tx),
        C::ComposerOpenStash => stash::open_picker(ui, tx),
        C::ComposerClose if create::is_asking(ui, Message::New) => {
            create::close(ui, Message::New, tx);
        }
        C::ComposerClose => close(ui, tx),
        C::ComposerDiscard => discard(ui, tx),
        C::ComposerFocusTo => people::focus(ui, Place::New, Field::To, tx),
        C::ComposerFocusCc => people::focus(ui, Place::New, Field::Cc, tx),
        C::ComposerFocusBcc => people::focus(ui, Place::New, Field::Bcc, tx),
        C::ComposerFocusSubject => tx.focus(Place::New.key("subject"), true),
        C::ComposerFocusMessage => tx.focus(Place::New.body_key(), true),
        command => {
            let account = account_of(command).and_then(|at| ui.data.accounts.all().get(at));
            if let Some(account_id) = account.map(|account| account.account_id.clone()) {
                select_account(ui, account_id);
            }
        }
    }
}
