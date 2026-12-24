//! Sending the reply.
//!
//! The conversation may close while this is under way. The user has pressed Send by then, so it goes on
//! with the draft as it was.

use super::session;
use crate::compose::drafts;
use crate::compose::letter::{Message, Place, Work, draft, letter, letter_for};
use crate::compose::people;
use crate::compose::send::to_prepare;
use crate::ui::Ui;
use crate::undo::held_send::{self, Held, describe_sent};
use crate::windows::WindowId;
use kisa_contracts::{
    AttachmentCapability, DraftDiscard, DraftInput, DraftKind, ReplyAction, SendResult, ThreadReply,
};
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

fn to_reply(draft: DraftInput, attachments: Vec<AttachmentCapability>) -> Option<ThreadReply> {
    let action = match draft.kind {
        DraftKind::Forward => ReplyAction::Forward,
        DraftKind::Reply => ReplyAction::Reply,
        DraftKind::ReplyAll => ReplyAction::ReplyAll,
        DraftKind::New => return None,
    };
    Some(ThreadReply {
        account_id: draft.account_id?,
        action,
        attachments,
        bcc: draft.bcc,
        body: draft.body,
        cc: draft.cc,
        draft_id: None,
        message_id: draft.message_id?,
        signature: draft.signature,
        thread_id: draft.thread_id?,
        to: draft.to,
    })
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
    let files = to_prepare(&draft);
    if files.is_empty() {
        send_prepared(ui, win, stamp, draft, Vec::new(), tx);
        return;
    }
    ui.ask(
        win,
        |service, done| service.prepare_outgoing_attachments(win, files, done),
        move |ui, reply, tx| match reply {
            Ok(files) => send_prepared(ui, win, stamp, draft, files, tx),
            Err(error) => failed(ui, win, stamp, error.message(), tx),
        },
    );
}

/// With a delay the draft is saved first: it is what Undo, a failure or a crash brings back.
fn send_prepared(
    ui: &mut Ui,
    win: WindowId,
    stamp: u64,
    draft: DraftInput,
    files: Vec<AttachmentCapability>,
    tx: &mut Tx,
) {
    let Some(message) = to_reply(draft.clone(), files) else {
        failed(ui, win, stamp, "Could not send message", tx);
        return;
    };
    let delay = u64::from(ui.data.app_settings.get().undo_send.seconds());
    if delay == 0 {
        send_now(ui, win, stamp, message, draft);
        return;
    }
    let (draft_id, subject) = (draft.id.clone(), draft.subject.clone());
    let hold = move |ui: &mut Ui, is_saved: bool, tx: &mut Tx| {
        if !is_saved {
            // Why has been said.
            if let Some(letter) = letter_for(ui, Place::Reply(win), stamp) {
                letter.work = None;
            }
            return;
        }
        let held = Held::Reply {
            message: Box::new(message),
            draft_id,
            subject,
        };
        held_send::send(ui, win, held, Duration::from_secs(delay), tx);
        // The engine deletes the draft itself once the message is out.
        if letter_for(ui, Place::Reply(win), stamp).is_some() {
            session::clear(ui, win, tx);
        }
    };
    if letter_for(ui, Place::Reply(win), stamp).is_some() {
        session::save(ui, win, tx, hold);
    } else {
        drafts::save(ui, win, draft, move |ui, reply, tx| {
            if let Err(error) = &reply {
                ui.show_error(win, error.message(), tx);
            }
            hold(ui, reply.is_ok(), tx);
        });
    }
}

fn send_now(ui: &mut Ui, win: WindowId, stamp: u64, message: ThreadReply, draft: DraftInput) {
    ui.ask(
        win,
        |service, done| service.send_thread_message(win, message, done),
        move |ui, reply, tx| match reply {
            Ok(SendResult::Sent { refused_recipients }) => {
                if letter_for(ui, Place::Reply(win), stamp).is_some() {
                    session::clear(ui, win, tx);
                }
                // It is out: a draft left behind would invite sending it again.
                let request = DraftDiscard {
                    account_id: draft.account_id,
                    draft_id: draft.id,
                    preserve_attachments: false,
                };
                drafts::discard(ui, win, request, move |ui, reply, tx| {
                    if let Err(error) = reply {
                        ui.show_error(win, error.message(), tx);
                    }
                });
                let (kind, message) = describe_sent(&refused_recipients);
                ui.toast(win, Toast::new(kind, message), tx);
            }
            Ok(SendResult::Canceled) => {
                if let Some(letter) = letter_for(ui, Place::Reply(win), stamp) {
                    letter.work = None;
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
