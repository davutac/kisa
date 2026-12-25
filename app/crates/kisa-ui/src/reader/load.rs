//! Reading the open conversation from the engine, and keeping it current while it is open.

use super::bodies;
use super::logo::logo;
use crate::data::pending::Change;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{MailThread, Reply, ThreadListChange, ThreadLoadRequest, ThreadSummary};
use rune::Tx;

#[derive(Default)]
pub struct Loading {
    is_under_way: bool,
    /// Something changed while a load was under way.
    is_wanted_again: bool,
    pub error: Option<String>,
}

/// Reads it in two steps. The cache answers at once; when that answer still waits for the server, for
/// inline images or to be marked read, a full load follows and replaces it. The full load runs even if
/// the conversation has closed by then: it was opened, so it is read.
pub fn load(ui: &mut Ui, win: WindowId) {
    let reader = ui.reader_mut(win);
    if reader.loading.is_under_way {
        reader.loading.is_wanted_again = true;
        return;
    }
    reader.loading.is_under_way = true;
    let (opening, key) = (reader.opening, reader.key.clone());

    // The list shows it as read now, rather than after the server knows.
    let read = Change::SetReadState { is_unread: false };
    let read = ui.data.pending.begin([key.clone()], read);
    let done = move |ui: &mut Ui| {
        // Marking it read is only saved by now, so nothing earlier is over.
        ui.data.pending.settle(read, &[]);
        let reader = ui.reader_mut(win);
        if reader.opening != opening {
            return;
        }
        reader.loading.is_under_way = false;
        if std::mem::take(&mut reader.loading.is_wanted_again) {
            load(ui, win);
        }
    };
    let request = ThreadLoadRequest {
        key: key.clone(),
        cached_only: true,
    };
    ui.ask(
        win,
        |service, done| service.load_thread(request, done),
        move |ui, reply, tx| {
            let awaits_server = reply.as_ref().is_ok_and(|thread| thread.awaits_server);
            show(ui, win, opening, reply, tx);
            if !awaits_server {
                done(ui);
                return;
            }
            let request = ThreadLoadRequest {
                key,
                cached_only: false,
            };
            ui.ask(
                win,
                |service, done| service.load_thread(request, done),
                move |ui, reply, tx| {
                    show(ui, win, opening, reply, tx);
                    done(ui);
                },
            );
        },
    );
}

/// `opening` tells the conversation this was asked for from one opened later in the same window.
fn show(ui: &mut Ui, win: WindowId, opening: u64, reply: Reply<MailThread>, tx: &mut Tx) {
    let reader = ui.reader_mut(win);
    if reader.opening != opening {
        return;
    }
    if reader.thread.is_none() {
        // The skeleton fades.
        tx.animated();
    }
    match reply {
        Ok(thread) => put(ui, win, thread, tx),
        // A failed second read keeps what is on screen.
        Err(error) if reader.thread.is_none() => {
            reader.loading.error = Some(error.message().to_owned());
        }
        Err(_) => {}
    }
}

/// Puts what was read into the conversation of this window.
pub(super) fn put(ui: &mut Ui, win: WindowId, thread: MailThread, tx: &mut Tx) {
    let reader = ui.reader_mut(win);
    let ids: Vec<_> = thread.messages.iter().map(|m| m.id.clone()).collect();
    reader.loading.error = None;
    reader.conversation.reconcile(&ids);
    reader.bodies.thread_changed(&thread);
    let brands: Vec<_> = thread
        .messages
        .iter()
        .filter_map(|m| Some((m.id.clone(), m.sender_brand.clone()?)))
        .collect();
    reader.thread = Some(thread);
    let pictures = brands
        .into_iter()
        .filter_map(|(id, brand)| Some((id, logo(&ui.images, &brand)?)))
        .collect();
    ui.reader_mut(win).pictures = pictures;
    bodies::sync(ui, win, tx);
}

/// What the engine said about the open conversation, if anything: the last word counts.
fn last_change(
    changes: &[ThreadListChange],
    is_open: impl Fn(&kisa_contracts::ThreadKey) -> bool,
) -> Option<&ThreadSummary> {
    changes.iter().rev().find_map(|change| match change {
        ThreadListChange::Upsert(thread) if is_open(&thread.key()) => Some(thread),
        // Deleted elsewhere. What is loaded can still be read, so it is not taken from under the
        // reader's eyes. An action here that takes the conversation away closes it by itself.
        _ => None,
    })
}

/// Whether one of the changes is of the conversation open there.
pub fn is_changed(ui: &Ui, win: WindowId, changes: &[ThreadListChange]) -> bool {
    ui.reader(win).is_some_and(|reader| {
        changes.iter().any(|change| match change {
            ThreadListChange::Upsert(thread) => thread.key() == reader.key,
            ThreadListChange::Remove(key) => *key == reader.key,
        })
    })
}

/// A summary carries no messages. When their number changed the conversation is read again from the
/// cache; otherwise only its labels moved.
pub fn threads_changed(ui: &mut Ui, win: WindowId, changes: &[ThreadListChange]) {
    let reader = ui.reader_mut(win);
    let Some(summary) = last_change(changes, |key| *key == reader.key) else {
        return;
    };
    match &mut reader.thread {
        Some(thread) if thread.messages.len() != summary.message_count as usize => {
            load(ui, win);
        }
        Some(thread) => {
            thread.labels.clone_from(&summary.labels);
            thread.places.clone_from(&summary.places);
        }
        None => {}
    }
}
