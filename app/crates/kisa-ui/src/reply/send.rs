//! Sending the reply.
//!
//! The conversation may close while this is under way. The user has pressed Send by then, so it goes on
//! with the draft as it was.

use super::session;
use crate::compose::letter::{Message, Place, Work, draft, letter, letter_for};
use crate::compose::people;
use crate::ui::Ui;
use crate::undo::held_send::{self, describe};
use crate::windows::WindowId;
use kisa_contracts::DraftInput;
use kisa_kit::ui::toast::Toast;
use rune::Tx;
use std::time::Duration;

/// `is_typed` counts the addresses that are still being typed, which a shortcut takes in first.
pub(crate) fn can_send(ui: &Ui, win: WindowId, is_typed: bool) -> bool {
    let Some(letter) = letter(ui, Place::Reply(win)) else {
        return false;
    };
    let has_only_addresses = if is_typed {
        people::can_commit_all(ui, Place::Reply(win))
    } else {
        !letter.has_invalid_recipient()
    };
    has_only_addresses
        && session::has_draft(ui, win)
        && !letter.is_busy()
        && !letter.shown().is_empty
}

pub(crate) fn send(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    if !can_send(ui, win, true)
        || !people::commit_all(ui, Place::Reply(win), true, tx)
        || !can_send(ui, win, false)
    {
        return;
    }
    let Some(draft) = draft(ui, Message::Reply(win)) else {
        return;
    };
    let letter = &mut ui.reader_mut(win).reply.letter;
    letter.work = Some(Work::Sending);
    let stamp = letter.stamp();
    let delay = u64::from(ui.data.app_settings.get().undo_send.seconds());
    // The draft is saved first: the conversation may close at once, and what was written must be safe by
    // then.
    let sent = draft.clone();
    let go_on = move |ui: &mut Ui, is_saved: bool, tx: &mut Tx| {
        if !is_saved {
            // Why has been said.
            if let Some(letter) = letter_for(ui, Place::Reply(win), stamp) {
                letter.work = None;
            }
            return;
        }
        if delay == 0 {
            send_now(ui, win, stamp, sent);
            return;
        }
        held_send::send(ui, win, sent, Duration::from_secs(delay), tx);
        // The engine deletes the draft itself once the message is out.
        if letter_for(ui, Place::Reply(win), stamp).is_some() {
            session::clear(ui, win, tx);
        }
    };
    session::save(ui, win, tx, go_on);
}

fn send_now(ui: &mut Ui, win: WindowId, stamp: u64, draft: DraftInput) {
    ui.ask(
        win,
        |service, done| service.send_draft(win, draft, done),
        move |ui, reply, tx| match reply {
            Ok(result) => {
                if letter_for(ui, Place::Reply(win), stamp).is_some() {
                    session::clear(ui, win, tx);
                }
                if let Some((kind, message)) = describe(&result) {
                    ui.toast(win, Toast::new(kind, message), tx);
                }
            }
            Err(error) => failed(ui, win, stamp, error.message(), tx),
        },
    );
}

fn failed(ui: &mut Ui, win: WindowId, stamp: u64, message: &str, tx: &mut Tx) {
    if let Some(letter) = letter_for(ui, Place::Reply(win), stamp) {
        letter.work = None;
    }
    ui.show_error(win, message, tx);
}
