//! New emails put aside: the list, and moving one between it and the form.
//!
//! A stash that is opened stays saved until the form saves it again, sends it or throws it away, so
//! that nothing is lost if the app stops meanwhile. The list leaves out the one in the form.

use super::letter::{Letter, Message, Place, Stored, draft, sender};
use super::{drafts, files, people};
use crate::nav::{self, Page};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, Draft, DraftChange, DraftDiscard, DraftId, DraftInput, DraftKind};
use kisa_kit::ui::command::CommandState;
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;

#[derive(Default)]
pub(crate) struct Stash {
    entries: Vec<Entry>,
    reads: u64,
    savings: u64,
    pub is_open: bool,
    pub picker: CommandState,
    /// The field that had the keyboard before the list opened, which gets it back.
    pub back: Option<String>,
}

struct Entry {
    draft: Draft,
    /// Which saving of it has not succeeded yet. This is then the only copy, so reading the list again
    /// keeps it.
    saving: Option<u64>,
}

impl Stash {
    /// The engine has this.
    pub fn put(&mut self, draft: Draft) {
        self.put_entry(Entry {
            draft,
            saving: None,
        });
    }

    fn put_unsaved(&mut self, draft: Draft) -> u64 {
        self.savings += 1;
        let saving = self.savings;
        self.put_entry(Entry {
            draft,
            saving: Some(saving),
        });
        saving
    }

    fn put_entry(&mut self, entry: Entry) {
        self.entries
            .retain(|other| other.draft.input.id != entry.draft.input.id);
        self.entries.push(entry);
        self.entries
            .sort_by_key(|entry| std::cmp::Reverse(entry.draft.updated_at));
    }

    pub fn remove(&mut self, id: &DraftId) -> Option<Draft> {
        let at = self
            .entries
            .iter()
            .position(|entry| entry.draft.input.id == *id)?;
        Some(self.entries.remove(at).draft)
    }

    fn saving(&self, id: &DraftId) -> Option<u64> {
        self.entries
            .iter()
            .find(|entry| entry.draft.input.id == *id)?
            .saving
    }

    fn get(&self, id: &DraftId) -> Option<&Draft> {
        self.entries
            .iter()
            .map(|entry| &entry.draft)
            .find(|draft| draft.input.id == *id)
    }
}

/// The stashes to choose from.
pub(crate) fn available(ui: &Ui) -> impl Iterator<Item = &Draft> {
    let compose = &ui.main().compose;
    compose
        .stash
        .entries
        .iter()
        .map(|entry| &entry.draft)
        .filter(|draft| draft.input.id != compose.letter.id)
}

/// Reads the list. What it held before is out of date, but for what is not saved yet.
pub(crate) fn load(ui: &mut Ui) {
    let accounts = ui.data.accounts.ids();
    let stash = &mut ui.main_mut().compose.stash;
    stash.reads += 1;
    stash.entries.retain(|entry| entry.saving.is_some());
    let read = stash.reads;
    ui.ask(
        MAIN,
        |service, done| service.list_stashed_drafts(MAIN, accounts, done),
        move |ui, reply, tx| {
            let stash = &mut ui.main_mut().compose.stash;
            if stash.reads != read {
                return;
            }
            match reply {
                Ok(drafts) => {
                    for draft in drafts {
                        if stash.saving(&draft.input.id).is_none() {
                            stash.put(draft);
                        }
                    }
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}

/// A draft changed, here or in another window.
pub(crate) fn changed(ui: &mut Ui, change: &DraftChange) {
    let is_known = |account_id: &Option<AccountId>| {
        account_id
            .as_ref()
            .is_none_or(|account_id| ui.data.accounts.contains(account_id))
    };
    match change {
        DraftChange::Upsert(draft)
            if draft.input.kind == DraftKind::New && is_known(&draft.input.account_id) =>
        {
            let stash = &mut ui.main_mut().compose.stash;
            // One that is still to be saved is newer.
            if stash.saving(&draft.input.id).is_none() {
                stash.put(draft.clone());
            }
        }
        DraftChange::Upsert(_) => {}
        DraftChange::Remove { draft_id, .. } => {
            ui.main_mut().compose.stash.remove(draft_id);
        }
    }
}

/// Saves what is in the form and keeps it in the list, so that something else can come into the form.
/// An empty form gives up the draft it may have come from.
fn put_away(ui: &mut Ui, tx: &mut Tx) {
    people::commit_all(ui, Place::New, false, tx);
    if ui.main().compose.letter.is_empty() {
        forget_stored(ui);
        return;
    }
    let Some(input) = draft(ui, Message::New) else {
        return;
    };
    let id = input.id.clone();
    let now = ui.clock.now();
    let kept = Draft {
        input: input.clone(),
        created_at: now,
        updated_at: now,
    };
    let saving = ui.main_mut().compose.stash.put_unsaved(kept);
    drafts::save(ui, MAIN, input, move |ui, reply, tx| match reply {
        Ok(saved) => {
            let stash = &mut ui.main_mut().compose.stash;
            // It may have been opened, changed and stashed again since.
            if stash.saving(&id) == Some(saving) {
                stash.put(saved);
            }
            ui.toast(MAIN, Toast::new(ToastKind::Success, "Draft stashed"), tx);
        }
        Err(error) => {
            ui.show_error(MAIN, error.message(), tx);
            take_back(ui, &id, saving, tx);
        }
    });
}

/// It could not be saved. A form that is still blank shows it again; else it stays in the list, from
/// where it can be opened and stashed once more.
fn take_back(ui: &mut Ui, id: &DraftId, saving: u64, tx: &mut Tx) {
    let compose = &mut ui.main_mut().compose;
    let is_free = compose.scheduled.is_none()
        && compose.letter.is_empty()
        && compose.letter.stored.is_none()
        && !compose.letter.create.has_unused_notes()
        && !compose.letter.is_busy();
    if nav::page(ui) == Page::Compose
        && is_free
        && ui.main().compose.stash.saving(id) == Some(saving)
        && let Some(draft) = ui.main_mut().compose.stash.remove(id)
    {
        show(ui, draft.input, tx);
    }
}

/// The form gave up a draft that the engine still has.
pub(crate) fn forget_stored(ui: &mut Ui) {
    let letter = &mut ui.main_mut().compose.letter;
    let Some(Stored { account_id }) = letter.stored.take() else {
        return;
    };
    let draft_id = letter.id.clone();
    ui.main_mut().compose.stash.remove(&draft_id);
    let request = DraftDiscard {
        account_id,
        draft_id,
        preserve_attachments: false,
    };
    drafts::discard(ui, MAIN, request, |ui, reply, tx| {
        if let Err(error) = reply {
            ui.show_error(MAIN, error.message(), tx);
        }
    });
}

pub(crate) fn can_stash(ui: &Ui) -> bool {
    let compose = &ui.main().compose;
    compose.scheduled.is_none() && !compose.letter.is_busy()
}

/// Puts the email in the form aside and starts another one in its place, from the same account. With
/// an empty form it opens the list.
pub(crate) fn stash(ui: &mut Ui, tx: &mut Tx) {
    if !can_stash(ui) {
        return;
    }
    people::commit_all(ui, Place::New, false, tx);
    if ui.main().compose.letter.is_empty() {
        if available(ui).next().is_some() {
            open_picker(ui, tx);
        }
        return;
    }
    super::leave::let_go_of_notes(ui, tx, |ui, yes, tx| {
        if yes {
            start_another(ui, tx);
        }
    });
}

fn start_another(ui: &mut Ui, tx: &mut Tx) {
    let account_id = sender(ui, Place::New).cloned();
    put_away(ui, tx);
    let blank = super::blank_letter(ui, account_id);
    super::put_letter(ui, blank);
    // The next email starts where this one was left.
    let field = tx.focused().map(str::to_owned);
    tx.focus(field.unwrap_or_else(|| Place::New.key("to")), false);
}

pub(crate) fn open_picker(ui: &mut Ui, tx: &mut Tx) {
    let stash = &mut ui.main_mut().compose.stash;
    stash.is_open = true;
    stash.picker.clear();
    stash.back = tx.focused().map(str::to_owned);
}

/// Closes the list and gives the keyboard back to the field that had it.
pub(crate) fn close_picker(ui: &mut Ui, tx: &mut Tx) {
    let stash = &mut ui.main_mut().compose.stash;
    stash.is_open = false;
    let back = stash.back.take();
    tx.focus(back.unwrap_or_else(|| Place::New.key("to")), false);
}

/// Puts a stash into the form. What the form held is stashed first.
pub(crate) fn open(ui: &mut Ui, id: &DraftId, tx: &mut Tx) {
    let compose = &mut ui.main_mut().compose;
    compose.stash.is_open = false;
    if compose.letter.id == *id || !can_stash(ui) {
        return;
    }
    let id = id.clone();
    super::leave::let_go_of_notes(ui, tx, move |ui, yes, tx| {
        if !yes {
            return;
        }
        put_away(ui, tx);
        if let Some(draft) = ui.main().compose.stash.get(&id).cloned() {
            show(ui, draft.input, tx);
        }
    });
}

/// Goes on with a draft that the engine has, at the first field that is still blank.
pub(crate) fn show(ui: &mut Ui, draft: DraftInput, tx: &mut Tx) {
    super::put_letter(ui, Letter::stored(draft));
    files::load_previews(ui, Message::New);
    super::focus_resumed(ui, tx);
}

/// Deletes a stash after asking.
pub(crate) fn discard(ui: &mut Ui, id: DraftId) {
    if !can_stash(ui) {
        return;
    }
    let question = Question::new("Discard this stash?")
        .description("This stashed email will be deleted.")
        .confirm_label("Discard")
        .cancel_label("Keep stash")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| {
            if yes {
                discard_now(ui, &id);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

fn discard_now(ui: &mut Ui, id: &DraftId) {
    let Some(draft) = ui.main_mut().compose.stash.remove(id) else {
        return;
    };
    let request = DraftDiscard {
        account_id: draft.input.account_id.clone(),
        draft_id: id.clone(),
        preserve_attachments: false,
    };
    drafts::discard(ui, MAIN, request, |ui, reply, tx| match reply {
        Ok(()) => {
            ui.toast(MAIN, Toast::new(ToastKind::Success, "Stash discarded"), tx);
        }
        Err(error) => {
            ui.main_mut().compose.stash.put(draft);
            ui.show_error(MAIN, error.message(), tx);
        }
    });
}
