//! A scheduled email in the form. It stays queued as it was last saved until an action here changes it.

use super::leave::Then;
use super::letter::{Letter, Message, Place, Work, draft, letter_for};
use super::{files, people, send};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    DraftInput, EpochMs, ScheduledEditAction, ScheduledEditResult, ScheduledEditSession,
    ScheduledSummary,
};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;

pub(crate) struct Editing {
    pub item: ScheduledSummary,
    /// The draft as the form shows it without an edit.
    saved: DraftInput,
}

pub(crate) fn open(ui: &mut Ui, session: ScheduledEditSession) {
    let letter = Letter::of(session.draft.input);
    super::put_letter(ui, letter);
    if let Some(saved) = draft(ui, Message::New) {
        ui.main_mut().compose.scheduled = Some(Editing {
            item: session.item,
            saved,
        });
    }
    files::load_previews(ui, Message::New);
}

pub(crate) fn is_dirty(ui: &Ui) -> bool {
    let editing = ui.main().compose.scheduled.as_ref();
    editing.is_some_and(|editing| draft(ui, Message::New).as_ref() != Some(&editing.saved))
}

/// Its time has passed while it was being edited.
pub(crate) fn is_overdue(ui: &Ui) -> bool {
    let editing = ui.main().compose.scheduled.as_ref();
    editing.is_some_and(|editing| editing.item.scheduled_at <= ui.clock.now())
}

/// Leaving never stashes, because the email stays queued as it was last saved. Edits go only if the
/// user agrees.
pub(crate) fn prepare_to_leave(ui: &mut Ui, tx: &mut Tx, then: Then) {
    if ui.main().compose.letter.is_busy() {
        then(ui, false, tx);
        return;
    }
    let_go_of_changes(ui, tx, then);
}

/// Asks whether changes that were not saved may go, if there are any.
pub(crate) fn let_go_of_changes(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    people::commit_all(ui, Place::New, false, tx);
    let compose = &ui.main().compose;
    let has_more = compose.delivery.picked.is_some() || compose.letter.create.has_unused_notes();
    if !is_dirty(ui) && !has_more {
        then(ui, true, tx);
        return;
    }
    let question = Question::new("Discard unsaved changes?")
        .description(
            "Your unsaved edits will be lost. The original scheduled email will remain queued.",
        )
        .confirm_label("Discard changes")
        .cancel_label("Keep editing")
        .destructive()
        .on_answer(then);
    ui.window_mut(MAIN).confirms.ask(question);
}

pub(crate) fn can_save(ui: &Ui) -> bool {
    is_dirty(ui) && send::can_send(ui, false)
}

pub(crate) fn save(ui: &mut Ui, tx: &mut Tx) {
    if ui.main().compose.letter.is_busy()
        || !people::commit_all(ui, Place::New, true, tx)
        || !can_save(ui)
    {
        return;
    }
    if let Some(draft) = draft(ui, Message::New) {
        run(ui, Work::Scheduling, ScheduledEditAction::Save { draft });
    }
}

pub(crate) fn send_now(ui: &mut Ui) {
    if let Some(draft) = draft(ui, Message::New) {
        let action = ScheduledEditAction::SendNow {
            allow_possible_duplicate: false,
            draft,
        };
        run(ui, Work::Sending, action);
    }
}

pub(crate) fn reschedule(ui: &mut Ui, at: EpochMs, _tx: &mut Tx) {
    if let Some(draft) = draft(ui, Message::New) {
        let action = ScheduledEditAction::Reschedule {
            allow_possible_duplicate: false,
            draft,
            scheduled_at: at,
        };
        run(ui, Work::Scheduling, action);
    }
}

pub(crate) fn discard(ui: &mut Ui) {
    if ui.main().compose.scheduled.is_none() || ui.main().compose.letter.is_busy() {
        return;
    }
    let question = Question::new("Discard scheduled email?")
        .description(
            "This permanently deletes the scheduled email and its draft. This cannot be undone.",
        )
        .confirm_label("Discard email")
        .cancel_label("Keep scheduled")
        .destructive()
        .on_answer(|ui: &mut Ui, yes, _| {
            if yes && !ui.main().compose.letter.is_busy() {
                run(ui, Work::Scheduling, ScheduledEditAction::Discard);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

/// Asks the engine for an action. Whether the email may already have been sent only the engine knows,
/// so the first request never claims that the user accepts it.
fn run(ui: &mut Ui, work: Work, action: ScheduledEditAction) {
    let compose = &mut ui.main_mut().compose;
    let Some(editing) = &compose.scheduled else {
        return;
    };
    let key = editing.item.key.clone();
    compose.letter.work = Some(work);
    let stamp = compose.letter.stamp();
    let asked = action.clone();
    ui.ask(
        MAIN,
        |service, done| service.finish_scheduled_mail_edit(MAIN, key, asked, done),
        move |ui, reply, tx| {
            let is_here = letter_for(ui, Place::New, stamp).is_some();
            match reply {
                Err(error) => failed(ui, stamp, error.message(), tx),
                Ok(ScheduledEditResult::PossibleDuplicate) if is_here => {
                    confirm_duplicate(ui, stamp, work, action, tx);
                }
                Ok(ScheduledEditResult::Saved(session)) => saved(ui, stamp, &action, session, tx),
                Ok(ScheduledEditResult::Finished) => finished(ui, stamp, &action, tx),
                Ok(ScheduledEditResult::PossibleDuplicate) => {}
            }
        },
    );
}

fn failure_of(action: &ScheduledEditAction) -> &'static str {
    match action {
        ScheduledEditAction::Save { .. } => "Could not save scheduled email",
        ScheduledEditAction::Reschedule { .. } => "Could not reschedule email",
        ScheduledEditAction::SendNow { .. } => "Could not send message",
        ScheduledEditAction::Discard => "Could not update scheduled email",
    }
}

fn failed(ui: &mut Ui, stamp: u64, message: &str, tx: &mut Tx) {
    if let Some(letter) = letter_for(ui, Place::New, stamp) {
        letter.work = None;
    }
    ui.show_error(MAIN, message, tx);
}

/// The form stays busy until the question is answered.
fn confirm_duplicate(
    ui: &mut Ui,
    stamp: u64,
    work: Work,
    action: ScheduledEditAction,
    tx: &mut Tx,
) {
    let (yes_label, accepted) = match action {
        ScheduledEditAction::Reschedule {
            draft,
            scheduled_at,
            allow_possible_duplicate: false,
        } => (
            "Reschedule",
            ScheduledEditAction::Reschedule {
                allow_possible_duplicate: true,
                draft,
                scheduled_at,
            },
        ),
        ScheduledEditAction::SendNow {
            draft,
            allow_possible_duplicate: false,
        } => (
            "Send again",
            ScheduledEditAction::SendNow {
                allow_possible_duplicate: true,
                draft,
            },
        ),
        other => {
            failed(ui, stamp, failure_of(&other), tx);
            return;
        }
    };
    let question = Question::new("Delivery could not be confirmed")
        .description(
            "This email may already have been sent. Check Sent first; continuing can create a \
             duplicate.",
        )
        .confirm_label(yes_label)
        .cancel_label("Keep scheduled")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| {
            if letter_for(ui, Place::New, stamp).is_none() {
                return;
            }
            if yes {
                run(ui, work, accepted);
            } else {
                ui.main_mut().compose.letter.work = None;
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

fn saved(
    ui: &mut Ui,
    stamp: u64,
    action: &ScheduledEditAction,
    session: ScheduledEditSession,
    tx: &mut Tx,
) {
    let message = match action {
        ScheduledEditAction::Save { .. } => "Scheduled email saved".to_owned(),
        ScheduledEditAction::Reschedule { scheduled_at, .. } => {
            let when = ui.clock.dates().date_time(*scheduled_at);
            format!("Rescheduled for {when}")
        }
        other => {
            failed(ui, stamp, failure_of(other), tx);
            return;
        }
    };
    if letter_for(ui, Place::New, stamp).is_some() {
        let is_rescheduled = matches!(action, ScheduledEditAction::Reschedule { .. });
        let picked = ui
            .main()
            .compose
            .delivery
            .picked
            .filter(|_| !is_rescheduled);
        // The engine has the draft, but not what the user asked AI for and what came of it.
        let letter = &mut ui.main_mut().compose.letter;
        letter.versions.stop_waiting();
        let create = std::mem::take(&mut letter.create);
        let versions = std::mem::take(&mut letter.versions);
        open(ui, session);
        let compose = &mut ui.main_mut().compose;
        compose.delivery.picked = picked;
        compose.letter.create = create;
        compose.letter.put_versions(versions);
    }
    ui.toast(MAIN, Toast::new(ToastKind::Success, message), tx);
}

fn finished(ui: &mut Ui, stamp: u64, action: &ScheduledEditAction, tx: &mut Tx) {
    let toast = match action {
        ScheduledEditAction::SendNow { .. } => Toast::new(ToastKind::Default, "Sending…"),
        ScheduledEditAction::Discard => Toast::new(ToastKind::Success, "Scheduled email discarded"),
        other => {
            failed(ui, stamp, failure_of(other), tx);
            return;
        }
    };
    ui.toast(MAIN, toast, tx);
    if letter_for(ui, Place::New, stamp).is_some() {
        super::finish(ui, tx);
    }
}
