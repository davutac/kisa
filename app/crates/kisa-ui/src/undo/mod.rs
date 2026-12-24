//! One level of Undo, for actions that show as done before the server answers.
//!
//! The offer appears with the action, as a toast with an Undo button; ⌘Z takes it too. When the
//! server answers, the toast is amended, or the offer withdrawn if nothing went through. A new offer
//! replaces the last one: that action stays done. Each window has its own offer.
//!
//! This module knows nothing about mail. `mailbox::actions` and [`held_send`] decide what undoing
//! means, and wait for the answer themselves so that they only reverse what happened.

pub mod held_send;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;

use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_kit::ui::toast::{Toast, ToastId, ToastKind, Toasts};
use rune::Tx;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

const DURATION: Duration = Duration::from_secs(8);
/// What stays until it is dismissed.
const FOREVER: Duration = Duration::from_secs(60 * 60 * 24 * 365);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OfferId(u64);

type Run = Box<dyn FnOnce(&mut Ui, &mut Tx)>;
type Act = Rc<dyn Fn(&mut Ui, &mut Tx)>;

/// An action that can be taken back.
pub struct Offer {
    pub message: String,
    /// What it was done to.
    pub description: Option<String>,
    /// For an action with a deadline of its own, which the toast then counts down to.
    pub until: Option<Duration>,
    /// What the toast says once Undo is pressed.
    pub undone_message: String,
    /// Takes the action back, and ends with [`undone`], now or after an answer.
    pub undo: Run,
}

/// What became of an action that is, or was, on offer.
pub enum Outcome {
    /// It went through as shown.
    Confirmed,
    /// It has run its course, as a sent message has: too late for Undo.
    Done { message: String, kind: ToastKind },
    /// Some of it went through. Undo reverses that part.
    Partial {
        message: String,
        description: String,
    },
    /// Nothing went through, so there is nothing to undo.
    Failed(Failure),
}

#[derive(Default)]
pub struct Failure {
    pub message: String,
    pub description: Option<String>,
    /// What the user can do about it.
    pub action: Option<(String, Act)>,
    /// Until it is dismissed, for a failure nothing else on screen shows.
    pub stays: bool,
}

struct Active {
    id: OfferId,
    toast: ToastId,
    offer: Offer,
}

/// One window's offer.
#[derive(Default)]
pub struct State {
    issued: u64,
    active: Option<Active>,
    /// The toasts of offers taken, until their undoing is done.
    undoing: HashMap<OfferId, ToastId>,
}

impl State {
    /// Whether ⌘Z has something to take back.
    pub fn is_offered(&self) -> bool {
        self.active.is_some()
    }

    /// Whether this offer still stands.
    pub(crate) fn offers(&self, id: OfferId) -> bool {
        self.active.as_ref().is_some_and(|active| active.id == id)
    }
}

pub fn offer(ui: &mut Ui, win: WindowId, offer: Offer, tx: &mut Tx) -> OfferId {
    if let Some(last) = ui.window_mut(win).undo.active.take() {
        dismiss(ui, win, last.toast, tx);
    }
    let state = &mut ui.window_mut(win).undo;
    state.issued += 1;
    let id = OfferId(state.issued);

    let mut toast = Toast::new(ToastKind::Success, &offer.message)
        .action("Undo", move |ui: &mut Ui, tx| take(ui, win, Some(id), tx))
        .on_dismiss(move |ui: &mut Ui, _| withdraw(ui, win, id));
    if let Some(description) = &offer.description {
        toast = toast.description(description);
    }
    toast = match offer.until {
        Some(until) => toast.countdown(until),
        None => toast.life(DURATION),
    };
    let toast = ui.toast(win, toast, tx);
    ui.window_mut(win).undo.active = Some(Active { id, toast, offer });
    id
}

/// Undo: the button of one offer, or ⌘Z for whichever stands.
pub fn take(ui: &mut Ui, win: WindowId, id: Option<OfferId>, tx: &mut Tx) {
    let state = &mut ui.window_mut(win).undo;
    let Some(active) = state
        .active
        .take_if(|active| id.is_none_or(|id| id == active.id))
    else {
        return;
    };
    dismiss(ui, win, active.toast, tx);
    // The inverse shows at once too. Only its failure is worth a second word.
    let toast = Toast::new(ToastKind::Success, active.offer.undone_message);
    let toast = ui.toast(win, toast, tx);
    ui.window_mut(win).undo.undoing.insert(active.id, toast);
    (active.offer.undo)(ui, tx);
}

/// The undoing of an offer is over, with what went wrong.
pub fn undone(ui: &mut Ui, win: WindowId, id: OfferId, result: Result<(), String>, tx: &mut Tx) {
    let toast = ui.window_mut(win).undo.undoing.remove(&id);
    if let Err(message) = result {
        amend(ui, win, toast, Toast::new(ToastKind::Error, message), tx);
    }
}

/// The server has answered. It is told even after the offer ended, so that somebody who undoes late
/// learns how it went.
pub fn settle(ui: &mut Ui, win: WindowId, id: OfferId, outcome: Outcome, tx: &mut Tx) {
    let state = &mut ui.window_mut(win).undo;
    let active = state.active.as_ref().filter(|active| active.id == id);
    let on_offer = active.map(|active| active.toast);
    let description = active.and_then(|active| active.offer.description.clone());
    let life = active.map(|active| active.offer.until.unwrap_or(DURATION));

    match outcome {
        Outcome::Confirmed => {}
        Outcome::Done { message, kind } => {
            withdraw(ui, win, id);
            let mut toast = Toast::new(kind, message);
            // It still says which one is done.
            if let Some(description) = description {
                toast = toast.description(description);
            }
            amend(ui, win, on_offer, toast, tx);
        }
        Outcome::Partial {
            message,
            description,
        } => {
            let mut toast = Toast::new(ToastKind::Error, message).description(description);
            if let Some(life) = life {
                toast = toast
                    .action("Undo", move |ui: &mut Ui, tx| take(ui, win, Some(id), tx))
                    .life(life);
            }
            amend(ui, win, on_offer, toast, tx);
        }
        Outcome::Failed(failure) => {
            withdraw(ui, win, id);
            let mut toast = Toast::new(ToastKind::Error, failure.message);
            if let Some(description) = failure.description {
                toast = toast.description(description);
            }
            if let Some((label, run)) = failure.action {
                toast = toast.action(label, move |ui: &mut Ui, tx| run(ui, tx));
            }
            if failure.stays {
                toast = toast.life(FOREVER);
            }
            amend(ui, win, on_offer, toast, tx);
        }
    }
}

fn withdraw(ui: &mut Ui, win: WindowId, id: OfferId) {
    ui.window_mut(win)
        .undo
        .active
        .take_if(|active| active.id == id);
}

/// In the place of a toast that is still shown, else as one of its own.
pub(crate) fn amend(
    ui: &mut Ui,
    win: WindowId,
    shown: Option<ToastId>,
    toast: Toast<Ui>,
    tx: &mut Tx,
) {
    let toasts = &mut ui.window_mut(win).toasts;
    match shown.filter(|id| toasts.is_shown(*id)) {
        Some(id) => {
            toasts.update(tx, id, toast);
        }
        None => {
            toasts.show(tx, toast);
        }
    }
}

fn dismiss(ui: &mut Ui, win: WindowId, toast: ToastId, tx: &mut Tx) {
    Toasts::dismiss(
        ui,
        move |ui: &mut Ui| &mut ui.window_mut(win).toasts,
        toast,
        tx,
    );
}
