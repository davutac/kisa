//! Sending a new email.

use super::letter::{Message, Place, Work, draft, letter, letter_for, sender};
use super::{drafts, people, schedule, scheduled};
use crate::ui::Ui;
use crate::undo::held_send::{self, Held, describe_sent};
use crate::windows::MAIN;
use kisa_contracts::{AttachmentCapability, DraftInput, NewMessage, PrepareAttachment, SendResult};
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

/// The message that carries a draft.
pub(crate) fn to_message(
    draft: DraftInput,
    attachments: Vec<AttachmentCapability>,
) -> Option<NewMessage> {
    Some(NewMessage {
        account_id: draft.account_id?,
        attachments,
        bcc: draft.bcc,
        body: draft.body,
        cc: draft.cc,
        draft_id: None,
        signature: draft.signature,
        subject: draft.subject,
        to: draft.to,
    })
}

pub(crate) fn to_prepare(draft: &DraftInput) -> Vec<PrepareAttachment> {
    draft
        .attachments
        .iter()
        .map(|file| PrepareAttachment {
            content_id: file.content_id.clone(),
            reference_id: file.reference_id.clone(),
        })
        .collect()
}

fn send(ui: &mut Ui) {
    let Some(draft) = draft(ui, Message::New) else {
        return;
    };
    let letter = &mut ui.main_mut().compose.letter;
    letter.work = Some(Work::Sending);
    let stamp = letter.stamp();
    let files = to_prepare(&draft);
    if files.is_empty() {
        send_prepared(ui, stamp, draft, Vec::new());
        return;
    }
    ui.ask(
        MAIN,
        |service, done| service.prepare_outgoing_attachments(MAIN, files, done),
        move |ui, reply, tx| match reply {
            Ok(files) if letter_for(ui, Place::New, stamp).is_some() => {
                send_prepared(ui, stamp, draft, files);
            }
            Ok(_) => {}
            Err(error) => failed(ui, stamp, error.message(), tx),
        },
    );
}

/// With a delay the draft is saved first: it is what Undo, a failure or a crash brings back.
fn send_prepared(ui: &mut Ui, stamp: u64, draft: DraftInput, files: Vec<AttachmentCapability>) {
    let Some(message) = to_message(draft.clone(), files) else {
        return;
    };
    let delay = u64::from(ui.data.app_settings.get().undo_send.seconds());
    if delay == 0 {
        send_now(ui, stamp, message);
        return;
    }
    drafts::save(ui, MAIN, draft.clone(), move |ui, reply, tx| match reply {
        Ok(_) if letter_for(ui, Place::New, stamp).is_some() => {
            ui.main_mut().compose.stash.remove(&draft.id);
            let held = Held::New {
                message: Box::new(message),
                draft: Box::new(draft),
            };
            held_send::send(ui, MAIN, held, Duration::from_secs(delay), tx);
            // The engine deletes the draft itself once the message is out.
            super::finish(ui, tx);
        }
        // The form went with its accounts. The email is saved, and nobody sees it off.
        Ok(_) => {}
        Err(error) => failed(ui, stamp, error.message(), tx),
    });
}

fn send_now(ui: &mut Ui, stamp: u64, message: NewMessage) {
    ui.ask(
        MAIN,
        |service, done| service.send_message(MAIN, message, done),
        move |ui, reply, tx| match reply {
            Ok(SendResult::Sent { refused_recipients }) => {
                let (kind, message) = describe_sent(&refused_recipients);
                ui.toast(MAIN, Toast::new(kind, message), tx);
                if letter_for(ui, Place::New, stamp).is_some() {
                    // It is out: a draft left behind would invite sending it again.
                    super::stash::forget_stored(ui);
                    super::finish(ui, tx);
                }
            }
            Ok(SendResult::Canceled) => {
                if let Some(letter) = letter_for(ui, Place::New, stamp) {
                    letter.work = None;
                }
            }
            Err(error) => failed(ui, stamp, error.message(), tx),
        },
    );
}

fn failed(ui: &mut Ui, stamp: u64, message: &str, tx: &mut Tx) {
    if let Some(letter) = letter_for(ui, Place::New, stamp) {
        letter.work = None;
    }
    ui.show_error(MAIN, message, tx);
}
