//! Sending a new email.

use super::letter::{Message, Place, Stored, Work, draft, letter, letter_for, sender};
use super::{drafts, people, schedule, scheduled};
use crate::ui::Ui;
use crate::undo::held_send::{self, describe};
use crate::windows::MAIN;
use kisa_contracts::DraftInput;
use kisa_kit::ui::toast::Toast;
use rune::Tx;
use std::time::Duration;

/// Whether the email is complete, for the button. `is_typed` counts the addresses that are still being
/// typed, which a shortcut takes in first.
pub(crate) fn can_send(ui: &Ui, is_typed: bool) -> bool {
    let Some(letter) = letter(ui, Place::New) else {
        return false;
    };
    let is_addressed = if is_typed {
        people::will_have_someone(ui, Place::New) && people::can_commit_all(ui, Place::New)
    } else {
        !letter.to.addresses.is_empty() && !letter.has_invalid_recipient()
    };
    is_addressed
        && !letter.is_busy()
        && sender(ui, Place::New).is_some()
        && !letter.has_blank_subject()
        && !letter.shown().is_empty
}

/// The big button and its shortcut: sends, or schedules for the time that was picked.
pub(crate) fn deliver(ui: &mut Ui, tx: &mut Tx) {
    if letter(ui, Place::New).is_none_or(|letter| letter.is_busy())
        || !people::commit_all(ui, Place::New, true, tx)
        || !can_send(ui, false)
    {
        return;
    }
    match ui.main().compose.delivery.picked {
        Some(at) => schedule::schedule(ui, at, tx),
        None if ui.main().compose.scheduled.is_some() => scheduled::send_now(ui),
        None => send(ui),
    }
}

/// The draft is saved first: the form may close at once, and what was written must be safe by then.
/// Without an Undo delay it stays until the answer.
fn send(ui: &mut Ui) {
    let Some(draft) = draft(ui, Message::New) else {
        return;
    };
    let letter = &mut ui.main_mut().compose.letter;
    letter.work = Some(Work::Sending);
    let stamp = letter.stamp();
    let delay = u64::from(ui.data.app_settings.get().undo_send.seconds());
    drafts::save(ui, MAIN, draft.clone(), move |ui, reply, tx| match reply {
        Ok(_) if letter_for(ui, Place::New, stamp).is_some() => {
            if delay == 0 {
                send_now(ui, stamp, draft);
                return;
            }
            ui.main_mut().compose.stash.remove(&draft.id);
            held_send::send(ui, MAIN, draft, Duration::from_secs(delay), tx);
            // The engine deletes the draft itself once the message is out.
            super::finish(ui, tx);
        }
        // The form went with its accounts. The email is saved, and nobody sees it off.
        Ok(_) => {}
        Err(error) => failed(ui, stamp, error.message(), tx),
    });
}

fn send_now(ui: &mut Ui, stamp: u64, draft: DraftInput) {
    let account_id = draft.account_id.clone();
    ui.ask(
        MAIN,
        |service, done| service.send_draft(MAIN, draft, done),
        move |ui, reply, tx| match reply {
            Ok(result) => {
                if letter_for(ui, Place::New, stamp).is_some() {
                    super::finish(ui, tx);
                }
                if let Some((kind, message)) = describe(&result) {
                    ui.toast(MAIN, Toast::new(kind, message), tx);
                }
            }
            Err(error) => {
                // The engine keeps the draft of what it could not send.
                if let Some(letter) = letter_for(ui, Place::New, stamp) {
                    letter.stored = Some(Stored { account_id });
                }
                failed(ui, stamp, error.message(), tx);
            }
        },
    );
}

fn failed(ui: &mut Ui, stamp: u64, message: &str, tx: &mut Tx) {
    if let Some(letter) = letter_for(ui, Place::New, stamp) {
        letter.work = None;
    }
    ui.show_error(MAIN, message, tx);
}
