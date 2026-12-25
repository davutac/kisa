//! Undo send: a message the engine holds for a while before it goes out.
//!
//! The composer has closed by then, and this outlives it. The engine has stored the message, and sends it
//! even if the app is closed meanwhile. Undo or a refusal makes it a draft again.

use super::{Failure, Offer, OfferId, Outcome, offer, settle, undone};
use crate::ui::Ui;
use crate::windows::WindowId;
use crate::{compose, reply};
use kisa_contracts::{CancelOutcome, DraftId, DraftInput, DraftKind, Reply, SendResult};
use kisa_kit::ui::toast::ToastKind;
use kisa_text::address::parse_mailbox;
use rune::Tx;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// The messages on hold, by their draft.
#[derive(Default)]
pub struct HeldSends(HashMap<DraftId, Progress>);

/// Undo is through once the hold is lifted and the send has answered too, whichever comes first:
/// only then is the draft back.
#[derive(Default)]
struct Progress {
    has_answered: bool,
    /// The engine agreed to take it back.
    canceled: Option<Undoing>,
}

struct Undoing {
    win: WindowId,
    offer: OfferId,
    restore: Option<DraftInput>,
}

/// Hands the message to the engine and offers Undo for `delay`, which is the setting's. Save the
/// draft before, and close the composer after.
pub fn send(ui: &mut Ui, win: WindowId, draft: DraftInput, delay: Duration, tx: &mut Tx) {
    let Some(account_id) = draft.account_id.clone() else {
        return;
    };
    let draft_id = draft.id.clone();
    let recipients = [&draft.to[..], &draft.cc, &draft.bcc].concat();
    let subject = draft.subject.clone();
    // The New email page opens the draft again after Undo. A conversation opens its own.
    let restore = (draft.kind == DraftKind::New).then(|| draft.clone());
    ui.held_sends
        .0
        .insert(draft_id.clone(), Progress::default());

    let undoing = (draft_id.clone(), restore.clone());
    let subject = subject.trim();
    // Two closures need the offer's id, and one of them is part of the offer.
    let taken = Rc::new(std::cell::Cell::new(None));
    let id = offer(
        ui,
        win,
        Offer {
            message: describe_recipients(&recipients),
            description: Some(
                if subject.is_empty() {
                    "No subject"
                } else {
                    subject
                }
                .to_owned(),
            ),
            until: Some(delay),
            undone_message: "Sending undone".to_owned(),
            undo: Box::new({
                let taken = Rc::clone(&taken);
                move |ui, _| {
                    let Some(offer) = taken.get() else { return };
                    let (draft_id, restore) = undoing;
                    let undoing = Undoing {
                        win,
                        offer,
                        restore,
                    };
                    // The engine puts the draft back before it answers, and the conversation opens
                    // it as it arrives, so it must expect it by then.
                    if undoing.restore.is_none() {
                        reply::expect_draft(ui, draft_id.clone());
                    }
                    let asked = draft_id.clone();
                    ui.ask(
                        win,
                        |service, done| service.cancel_send(win, account_id, asked, done),
                        move |ui, reply, tx| canceled(ui, &draft_id, undoing, reply, tx),
                    );
                }
            }),
        },
        tx,
    );
    taken.set(Some(id));

    let kept_in = if restore.is_some() {
        "It is in Stash."
    } else {
        "Your reply is back in the conversation."
    };
    ui.ask(
        win,
        |service, done| service.send_draft(win, draft, done),
        move |ui, reply, tx| {
            let was_canceled = matches!(reply, Ok(SendResult::Canceled));
            let outcome = to_outcome(reply, kept_in, restore);
            settle(ui, win, id, outcome, tx);
            answered(ui, &draft_id, was_canceled, tx);
        },
    );
}

fn to_outcome(reply: Reply<SendResult>, kept_in: &str, restore: Option<DraftInput>) -> Outcome {
    match reply {
        Ok(result) => match describe(&result) {
            Some((kind, message)) => Outcome::Done { message, kind },
            None => Outcome::Confirmed,
        },
        // The composer is gone by now, so this stays until it is dismissed.
        Err(error) => Outcome::Failed(Failure {
            message: "Message not sent".to_owned(),
            description: Some(format!("{}. {kept_in}", error.message())),
            action: restore.map(|draft| {
                let open: super::Act =
                    Rc::new(move |ui, tx| compose::reopen(ui, draft.clone(), tx));
                ("Open".to_owned(), open)
            }),
            stays: true,
        }),
    }
}

fn canceled(
    ui: &mut Ui,
    draft_id: &DraftId,
    undoing: Undoing,
    reply: Reply<CancelOutcome>,
    tx: &mut Tx,
) {
    let refusal = match reply {
        Ok(CancelOutcome::Canceled) => {
            reply::forget_expected_draft(ui, draft_id);
            let has_answered = match ui.held_sends.0.get_mut(draft_id) {
                Some(progress) => {
                    progress.canceled = Some(undoing);
                    progress.has_answered
                }
                None => return restore(ui, undoing, tx),
            };
            if has_answered {
                finish(ui, draft_id, tx);
            }
            return;
        }
        Ok(CancelOutcome::TooLate) => "Too late to undo: the message is on its way".to_owned(),
        Err(error) => error.message().to_owned(),
    };
    reply::forget_expected_draft(ui, draft_id);
    undone(ui, undoing.win, undoing.offer, Err(refusal), tx);
}

fn answered(ui: &mut Ui, draft_id: &DraftId, was_canceled: bool, tx: &mut Tx) {
    if !was_canceled {
        // It went out or failed, so an Undo under way is refused.
        ui.held_sends.0.remove(draft_id);
        return;
    }
    if let Some(progress) = ui.held_sends.0.get_mut(draft_id) {
        progress.has_answered = true;
        if progress.canceled.is_some() {
            finish(ui, draft_id, tx);
        }
    }
}

fn finish(ui: &mut Ui, draft_id: &DraftId, tx: &mut Tx) {
    let progress = ui.held_sends.0.remove(draft_id);
    if let Some(undoing) = progress.and_then(|progress| progress.canceled) {
        restore(ui, undoing, tx);
    }
}

fn restore(ui: &mut Ui, undoing: Undoing, tx: &mut Tx) {
    undone(ui, undoing.win, undoing.offer, Ok(()), tx);
    if let Some(draft) = undoing.restore {
        compose::reopen(ui, draft, tx);
    }
}

fn describe_recipients(recipients: &[String]) -> String {
    let Some(first) = recipients.first() else {
        return "Sending…".to_owned();
    };
    let name = parse_mailbox(first).map_or_else(
        || first.clone(),
        |mailbox| mailbox.name.unwrap_or(mailbox.address),
    );
    match recipients.len() - 1 {
        0 => format!("Sending to {name}"),
        others => format!("Sending to {name} +{others}"),
    }
}

/// What to say of a message once its Undo delay is over; nothing of one that was taken back. A server
/// can take a message and refuse some of its recipients. That is still a send, so say who missed it and
/// do not invite to send again.
pub fn describe(result: &SendResult) -> Option<(ToastKind, String)> {
    match result {
        SendResult::Canceled => None,
        SendResult::Waiting => Some((
            ToastKind::Warning,
            "Not sent yet. It is in Scheduled and goes out once it can.".to_owned(),
        )),
        SendResult::Unconfirmed => Some((
            ToastKind::Warning,
            "The mail server did not confirm this message, so it may have been sent. Kisa is \
             looking for it in your sent mail. Do not send it again yet."
                .to_owned(),
        )),
        SendResult::NeedsAttention => Some((
            ToastKind::Warning,
            "Message not sent. It is in Scheduled and needs your attention.".to_owned(),
        )),
        SendResult::Sent { refused_recipients } if refused_recipients.is_empty() => {
            Some((ToastKind::Success, "Message sent".to_owned()))
        }
        SendResult::Sent { refused_recipients } => Some((
            ToastKind::Warning,
            format!(
                "Message sent, but the server refused {}",
                refused_recipients.join(", ")
            ),
        )),
    }
}

#[cfg(test)]
mod tests;
