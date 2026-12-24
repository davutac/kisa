//! What is written to and read from the store of drafts, one thing at a time and in the order asked, so
//! that an old save never lands after what came later, and a conversation never reads its draft while
//! it is still being saved.
//!
//! The queue outlives the page and even the accounts: each answer carries it on to the next.

use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{Done, Draft, DraftDiscard, DraftInput, KisaService, Reply, ThreadKey};
use rune::Tx;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Operation = Box<dyn FnOnce(&Ui, Queue) + Send>;

#[derive(Clone, Default)]
pub(crate) struct Queue(Arc<Mutex<Line>>);

#[derive(Default)]
struct Line {
    waiting: VecDeque<Operation>,
    is_running: bool,
}

impl Queue {
    fn line(&self) -> MutexGuard<'_, Line> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start_next(&self, ui: &Ui) {
        let next = {
            let mut line = self.line();
            if line.is_running {
                return;
            }
            let next = line.waiting.pop_front();
            line.is_running = next.is_some();
            next
        };
        if let Some(run) = next {
            run(ui, self.clone());
        }
    }
}

fn enqueue<T: Send + 'static>(
    ui: &Ui,
    win: WindowId,
    call: impl FnOnce(&Ui, &dyn KisaService, Done<T>) + Send + 'static,
    then: impl FnOnce(&mut Ui, Reply<T>, &mut Tx) + Send + 'static,
) {
    let queue = ui.main().compose.drafts.clone();
    queue.line().waiting.push_back(Box::new(move |ui, queue| {
        ui.ask(
            win,
            |service, done| call(ui, service, done),
            move |ui, reply, tx| {
                queue.line().is_running = false;
                then(ui, reply, tx);
                queue.start_next(ui);
            },
        );
    }));
    queue.start_next(ui);
}

pub(crate) fn save(
    ui: &Ui,
    win: WindowId,
    mut draft: DraftInput,
    then: impl FnOnce(&mut Ui, Reply<Draft>, &mut Tx) + Send + 'static,
) {
    let call = move |ui: &Ui, service: &dyn KisaService, done| {
        // The account of a new email may have gone while it waited. The engine refuses a draft of an
        // account that it does not know, but keeps one without.
        let is_gone = draft
            .account_id
            .as_ref()
            .is_some_and(|account_id| !ui.data.accounts.contains(account_id));
        if is_gone && draft.thread_id.is_none() {
            draft.account_id = None;
            draft.signature = None;
        }
        service.save_draft(win, draft, done);
    };
    if win == MAIN {
        enqueue(ui, win, call, then);
    } else {
        // A window that closes takes its references to attached files with it, so its last save must
        // not wait. Its earlier ones have been asked for in order.
        ui.ask(win, |service, done| call(ui, service, done), then);
    }
}

pub(crate) fn discard(
    ui: &Ui,
    win: WindowId,
    request: DraftDiscard,
    then: impl FnOnce(&mut Ui, Reply<()>, &mut Tx) + Send + 'static,
) {
    enqueue(
        ui,
        win,
        |_, service, done| service.discard_draft(request, done),
        then,
    );
}

pub(crate) fn load_for_thread(
    ui: &Ui,
    win: WindowId,
    key: ThreadKey,
    then: impl FnOnce(&mut Ui, Reply<Option<Draft>>, &mut Tx) + Send + 'static,
) {
    enqueue(
        ui,
        win,
        move |_, service, done| service.load_thread_draft(win, key, done),
        then,
    );
}
