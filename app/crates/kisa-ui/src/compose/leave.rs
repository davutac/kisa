//! Letting go of the form. What was written is saved before it goes, or the form stays.

use super::letter::{Letter, Message, Place, Stored, Work, draft};
use super::{drafts, people, scheduled, stash};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::DraftInput;
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;

/// Whoever waits to hear whether the form may go.
pub(crate) type Then = Box<dyn FnOnce(&mut Ui, bool, &mut Tx) + Send>;

pub(crate) fn prepare(ui: &mut Ui, tx: &mut Tx, then: Then) {
    if ui.main().compose.scheduled.is_some() {
        scheduled::prepare_to_leave(ui, tx, then);
        return;
    }
    let letter = &ui.main().compose.letter;
    if letter.work == Some(Work::Leaving) {
        ui.main_mut().compose.leaving.push(then);
        return;
    }
    if letter.is_busy() {
        then(ui, false, tx);
        return;
    }
    people::commit_all(ui, Place::New, false, tx);
    if ui.main().compose.letter.is_empty() {
        stash::forget_stored(ui);
        then(ui, true, tx);
        return;
    }
    let compose = &mut ui.main_mut().compose;
    compose.letter.work = Some(Work::Leaving);
    compose.leaving.push(then);
    save(ui);
}

/// Asks whether notes for AI that no text was written from may go, if there are any: no draft keeps
/// them. For a scheduled email they are among the changes that its own question is about.
pub(crate) fn let_go_of_notes(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    let compose = &ui.main().compose;
    if compose.scheduled.is_some() || !compose.letter.create.has_unused_notes() {
        then(ui, true, tx);
        return;
    }
    let question = Question::new("Discard your notes?")
        .description("Your notes for AI have not been turned into an email, and are not kept.")
        .confirm_label("Discard notes")
        .cancel_label("Keep editing")
        .destructive()
        .on_answer(then);
    ui.window_mut(MAIN).confirms.ask(question);
}

fn save(ui: &mut Ui) {
    let Some(input) = draft(ui, Message::New) else {
        return;
    };
    let stamp = ui.main().compose.letter.stamp();
    let saving = input.clone();
    drafts::save(ui, MAIN, input, move |ui, reply, tx| {
        let letter = &mut ui.main_mut().compose.letter;
        if letter.stamp() != stamp {
            return;
        }
        let is_saved = match reply {
            Ok(saved) => {
                letter.stored = Some(Stored {
                    account_id: saved.input.account_id,
                });
                people::commit_all(ui, Place::New, false, tx);
                if draft(ui, Message::New).as_ref() != Some(&saving) {
                    // Typing went on while it was being saved.
                    save(ui);
                    return;
                }
                ui.toast(MAIN, Toast::new(ToastKind::Success, "Draft stashed"), tx);
                true
            }
            Err(error) => {
                ui.show_error(MAIN, error.message(), tx);
                false
            }
        };
        let compose = &mut ui.main_mut().compose;
        compose.letter.work = None;
        for then in std::mem::take(&mut compose.leaving) {
            then(ui, is_saved, tx);
        }
    });
}

/// Every account is gone, and the page is about to go with them: saves what is in the form without
/// one. The answer may find another page, so nothing waits for it.
pub(crate) fn save_at_once(ui: &mut Ui, tx: &mut Tx) {
    people::commit_all(ui, Place::New, false, tx);
    let letter: &Letter = &ui.main().compose.letter;
    if letter.is_empty() {
        return;
    }
    if let Some(input) = draft(ui, Message::New) {
        keep(ui, input);
    }
}

fn keep(ui: &Ui, input: DraftInput) {
    drafts::save(ui, MAIN, input, |ui, reply, tx| {
        if let Err(error) = reply {
            ui.show_error(MAIN, error.message(), tx);
        }
    });
}
