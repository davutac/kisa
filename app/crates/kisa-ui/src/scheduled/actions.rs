//! What the list does with an email. Each names the one it was asked for by its key, so that an
//! answer that comes later, or a list that has changed by then, cannot turn it to another.

use super::{feed, refresh};
use crate::compose;
use crate::nav::{self, Page};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{DeliveryState, Reply, ScheduledKey, ScheduledSummary};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;

/// One that is being sent is out of the user's hands.
pub(super) fn can_act(item: &ScheduledSummary) -> bool {
    item.delivery_state != DeliveryState::Sending
}

fn can_act_on(ui: &Ui, key: &ScheduledKey) -> bool {
    let row = ui.main().scheduled.list.get(key);
    row.is_some_and(|row| can_act(&row.item))
}

/// Opens an email in the form.
pub(super) fn open(ui: &mut Ui, key: ScheduledKey, _tx: &mut Tx) {
    if ui.main().scheduled.opening.is_some() || !can_act_on(ui, &key) {
        return;
    }
    ui.main_mut().scheduled.opening = Some(key.clone());
    let asked = key.clone();
    ui.ask(
        MAIN,
        move |service, done| service.begin_scheduled_mail_edit(MAIN, asked, done),
        move |ui, reply, tx| {
            let state = &mut ui.main_mut().scheduled;
            // The page was left meanwhile, so nobody waits for it any more.
            if state.opening.as_ref() != Some(&key) {
                return;
            }
            state.opening = None;
            match reply {
                Ok(session) if nav::page(ui) == Page::Scheduled => {
                    let state = &mut ui.main_mut().scheduled;
                    state.selected = Some(key);
                    state.was_editing = true;
                    compose::open_scheduled(ui, session, tx);
                }
                Ok(_) => {}
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}

/// Takes an email off the schedule and puts its draft into the stash, or back into its conversation.
pub(super) fn cancel(ui: &mut Ui, key: ScheduledKey) {
    if !can_act_on(ui, &key) {
        return;
    }
    let row = ui.main().scheduled.list.get(&key);
    let done = if row.is_some_and(|row| row.item.is_reply) {
        "Canceled. Your reply is back in its conversation."
    } else {
        "Schedule canceled. Draft moved to Stash."
    };
    let asked = key.clone();
    ui.ask(
        MAIN,
        |service, done| service.cancel_scheduled_mail_to_stash(asked, done),
        move |ui, reply, tx| {
            removed(ui, &key, reply, done, tx);
        },
    );
}

pub(super) fn ask_to_discard(ui: &mut Ui, key: ScheduledKey) {
    if !can_act_on(ui, &key) {
        return;
    }
    let row = ui.main().scheduled.list.get(&key);
    let what = if row.is_some_and(|row| row.item.is_reply) {
        "reply"
    } else {
        "email"
    };
    let question = Question::new(format!("Discard scheduled {what}?"))
        .description(format!(
            "This permanently deletes the scheduled {what} and its draft. This cannot be undone."
        ))
        .confirm_label(format!("Discard {what}"))
        .cancel_label("Keep scheduled")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| answered_discard(ui, key, yes));
    ui.window_mut(MAIN).confirms.ask(question);
}

pub(super) fn answered_discard(ui: &mut Ui, key: ScheduledKey, yes: bool) {
    if !yes {
        return;
    }
    let asked = key.clone();
    ui.ask(
        MAIN,
        |service, done| service.discard_scheduled_mail(asked, done),
        move |ui, reply, tx| {
            removed(ui, &key, reply, "Scheduled email discarded.", tx);
        },
    );
}

fn removed(ui: &mut Ui, key: &ScheduledKey, reply: Reply<()>, done: &str, tx: &mut Tx) {
    if let Err(error) = reply {
        ui.show_error(MAIN, error.message(), tx);
        return;
    }
    ui.main_mut().scheduled.feed.remove(key);
    tx.animated();
    refresh(ui, tx);
    ui.toast(MAIN, Toast::new(ToastKind::Success, done), tx);
}

pub(super) fn try_again(ui: &mut Ui) {
    feed::reload(ui);
}
