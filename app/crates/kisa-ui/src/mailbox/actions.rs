//! Everything that changes mail: from a row, a selection, an open conversation, a menu or a key.
//!
//! An action shows at once, in every window, through `data::pending`. The engine saves it, changes the
//! server and the cache as soon as there is a connection, and then answers, which drops the pending
//! change, so a refusal puts back what the cache still has. The toast appears with the change, and a
//! failure amends it.
//!
//! Each account is asked by itself. One that is offline answers late, and what another refused must not
//! look done until then.
//!
//! Undo before the answer goes to the engine at once, which takes back or reverses what it was asked
//! for: waiting here would lose it if Kisa were closed first. It leaves out the conversations that are
//! known not to have changed.

use super::plans::{Plan, Reversal, plan};
use crate::data::pending::{Change, PendingId};
use crate::ui::Ui;
use crate::undo::{self, Failure, Offer, OfferId, Outcome};
use crate::windows::{MAIN, WindowId};
use crate::{mailbox, reader};
use kisa_contracts::{
    BulkRequest, BulkResult, Done, LabelId, MAX_BULK_THREADS, Reply, ThreadKey, UserError, fallback,
};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastId, ToastKind};
use rune::Tx;
use std::collections::{BTreeMap, HashSet};

/// Something done to conversations. What may be done to which is in
/// [`availability`](super::availability).
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    /// Out of the Inbox. Only for conversations in it, so that Undo returns only what left it.
    Archive,
    /// Cannot be undone: ask with [`confirm_delete_forever`].
    DeleteForever,
    /// Archive's way back. Kisa offers it in an open conversation only.
    MoveToInbox,
    NotSpam,
    ReportSpam,
    SetLabel(LabelChange),
    SetStarred(bool),
    /// The state to move to.
    SetUnread(bool),
    Trash,
}

/// A label put on or taken off. Its id belongs to one account, so the threads must too.
#[derive(Clone, PartialEq, Eq)]
pub struct LabelChange {
    pub applied: bool,
    pub id: LabelId,
    /// Conversations carry the user's labels by name.
    pub name: String,
}

impl Action {
    /// Whether it takes the conversation out of what is being read.
    fn leaves(&self) -> bool {
        matches!(
            self,
            Self::Archive | Self::DeleteForever | Self::NotSpam | Self::ReportSpam | Self::Trash
        )
    }
}

/// What an action is on. A selection says so in its toast, even one of a single conversation.
#[derive(Clone)]
pub enum Threads {
    One(ThreadKey),
    Selection(Vec<ThreadKey>),
}

impl Threads {
    pub fn keys(&self) -> &[ThreadKey] {
        match self {
            Self::One(key) => std::slice::from_ref(key),
            Self::Selection(keys) => keys,
        }
    }
}

impl From<ThreadKey> for Threads {
    fn from(key: ThreadKey) -> Self {
        Self::One(key)
    }
}

impl From<Vec<ThreadKey>> for Threads {
    fn from(keys: Vec<ThreadKey>) -> Self {
        Self::Selection(keys)
    }
}

/// Does something to one conversation or a selection, on behalf of a window, which shows the toast.
///
/// A conversation that is being read there is closed when the action takes it away: at once in the main
/// window, and once it is done in its own window, which could not report a failure after closing.
pub fn act(ui: &mut Ui, win: WindowId, action: Action, threads: impl Into<Threads>, tx: &mut Tx) {
    start(ui, win, &action, threads.into(), true, tx);
}

/// Asks before deleting for good. `subject` is the conversation's, if there is one to name.
pub fn confirm_delete_forever(
    ui: &mut Ui,
    win: WindowId,
    threads: impl Into<Threads>,
    subject: &str,
) {
    let threads = threads.into();
    let question = match &threads {
        Threads::One(_) => Question::new("Delete conversation?")
            .subject(subject)
            .description(
                "This conversation will be permanently deleted from the mail server. This action \
                 cannot be undone.",
            ),
        Threads::Selection(keys) => {
            let count = count(keys.len());
            Question::new(format!("Delete {count}?")).description(format!(
                "{count} will be permanently deleted from the mail server. This action cannot be \
                 undone."
            ))
        }
    };
    ui.window_mut(win).confirms.ask(
        question
            .confirm_label("Delete forever")
            .destructive()
            .on_answer(move |ui: &mut Ui, yes, tx| {
                if yes {
                    act(ui, win, Action::DeleteForever, threads, tx);
                }
            }),
    );
}

/// Copies the latest one-time code in a conversation and marks it read. `then` learns whether it was
/// copied, for the control's own check mark: success gets no toast.
pub fn copy_one_time_code(
    ui: &mut Ui,
    win: WindowId,
    key: ThreadKey,
    is_unread: bool,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    let thread = key.clone();
    ui.ask(
        win,
        |service, done| service.copy_one_time_code(key, done),
        move |ui, reply, tx| {
            if reply.is_err() {
                ui.show_error(win, fallback::COPY_ONE_TIME_CODE, tx);
            } else if is_unread {
                start(ui, win, &Action::SetUnread(false), thread.into(), false, tx);
            }
            then(ui, reply.is_ok(), tx);
        },
    );
}

fn count(threads: usize) -> String {
    let plural = if threads == 1 { "" } else { "s" };
    format!("{threads} conversation{plural}")
}

// ---------------------------------------------------------------- One action's life

/// Actions the engine has not answered, or that can still be undone.
#[derive(Default)]
pub struct Runs {
    issued: u64,
    open: BTreeMap<u64, Run>,
}

struct Run {
    win: WindowId,
    keys: Vec<ThreadKey>,
    failure: &'static str,
    reversal: Option<Reversal>,
    /// The conversation's own window closes once it is done.
    closes: bool,
    feedback: Feedback,
    /// How many accounts have not answered.
    unanswered: usize,
    failed: Vec<ThreadKey>,
    /// Why, from the first account that said.
    error: Option<UserError>,
}

enum Feedback {
    Offer(OfferId),
    Toast(ToastId),
    /// The control shows success itself.
    Inline,
}

fn start(
    ui: &mut Ui,
    win: WindowId,
    action: &Action,
    threads: Threads,
    has_toast: bool,
    tx: &mut Tx,
) {
    let keys = threads.keys().to_vec();
    if keys.is_empty() {
        return;
    }
    if keys.len() > MAX_BULK_THREADS {
        let limit = "Select up to 5,000 conversations. Narrow the selection first.";
        ui.show_error(win, limit, tx);
        return;
    }
    let Plan {
        change,
        message,
        failure,
        undo: reversal,
    } = plan(action, matches!(threads, Threads::Selection(_)));

    let is_open = action.leaves()
        && ui
            .reader(win)
            .is_some_and(|reader| keys == [reader.key().clone()]);
    let parts = begin(ui, &keys, &change);
    let unanswered = parts.len();
    mailbox::refresh(ui, tx);

    forget_finished(ui);
    ui.runs.issued += 1;
    let number = ui.runs.issued;
    let is_one = matches!(threads, Threads::One(_));
    for (pending, threads) in parts {
        let asked = threads.clone();
        let then = move |ui: &mut Ui, reply: Reply<BulkResult>, tx: &mut Tx| {
            settle(ui, pending, &reply, tx);
            answered(ui, number, asked, reply, tx);
        };
        if is_one {
            let key = threads[0].clone();
            ui.ask(
                win,
                |service, done| send_one(service, action, key, done),
                move |ui, reply, tx| {
                    let reply = reply.map(|()| BulkResult {
                        failed: Vec::new(),
                        succeeded: threads,
                    });
                    then(ui, reply, tx);
                },
            );
        } else {
            let request = BulkRequest {
                is_undo: false,
                operation: change.operation(),
                threads,
            };
            ui.ask(
                win,
                |service, done| service.bulk_mutate_threads(request, done),
                then,
            );
        }
    }

    if is_open && win == MAIN {
        reader::close(ui, win, tx);
    }
    let feedback = match &reversal {
        Some(reversal) => Feedback::Offer(undo::offer(
            ui,
            win,
            Offer {
                message: message.to_owned(),
                description: None,
                until: None,
                undone_message: reversal.message.to_owned(),
                undo: Box::new(move |ui, tx| take_back(ui, number, tx)),
            },
            tx,
        )),
        None if has_toast => {
            Feedback::Toast(ui.toast(win, Toast::new(ToastKind::Success, message), tx))
        }
        None => Feedback::Inline,
    };
    ui.runs.open.insert(
        number,
        Run {
            win,
            keys,
            failure,
            reversal,
            closes: is_open && win != MAIN,
            feedback,
            unanswered,
            failed: Vec::new(),
            error: None,
        },
    );
}

/// Shows a change for each account by itself, in the order selected.
fn begin(ui: &mut Ui, keys: &[ThreadKey], change: &Change) -> Vec<(PendingId, Vec<ThreadKey>)> {
    let mut parts: Vec<Vec<ThreadKey>> = Vec::new();
    for key in keys {
        match parts
            .iter_mut()
            .find(|part| part[0].account_id == key.account_id)
        {
            Some(part) => part.push(key.clone()),
            None => parts.push(vec![key.clone()]),
        }
    }
    parts
        .into_iter()
        .map(|part| {
            let pending = ui.data.pending.begin(part.iter().cloned(), change.clone());
            (pending, part)
        })
        .collect()
}

fn send_one(
    service: &dyn kisa_contracts::KisaService,
    action: &Action,
    key: ThreadKey,
    done: Done<()>,
) {
    let system =
        |name: &str| LabelId::new(name).unwrap_or_else(|_| unreachable!("the name is not empty"));
    use crate::data::label_names::{INBOX, STARRED};
    match action {
        Action::Archive => service.set_thread_label(key, system(INBOX), false, done),
        Action::DeleteForever => service.delete_thread_forever(key, done),
        Action::MoveToInbox => service.set_thread_label(key, system(INBOX), true, done),
        Action::NotSpam => service.mark_thread_not_spam(key, done),
        Action::ReportSpam => service.report_thread_spam(key, done),
        Action::SetLabel(label) => {
            service.set_thread_label(key, label.id.clone(), label.applied, done);
        }
        Action::SetStarred(is_starred) => {
            service.set_thread_label(key, system(STARRED), *is_starred, done);
        }
        Action::SetUnread(is_unread) => service.set_thread_read_state(key, *is_unread, done),
        Action::Trash => service.trash_thread(key, done),
    }
}

/// Drops the actions that are answered and whose Undo is gone.
fn forget_finished(ui: &mut Ui) {
    let mut open = std::mem::take(&mut ui.runs.open);
    open.retain(|_, run| {
        run.unanswered > 0
            || matches!(run.feedback, Feedback::Offer(offer)
                if ui.window(run.win).is_some_and(|window| window.undo.offers(offer)))
    });
    ui.runs.open = open;
}

/// One account has answered for the conversations asked of it.
fn answered(
    ui: &mut Ui,
    number: u64,
    asked: Vec<ThreadKey>,
    reply: Reply<BulkResult>,
    tx: &mut Tx,
) {
    let Some(run) = ui.runs.open.get_mut(&number) else {
        return;
    };
    let earlier = run.failed.len();
    run.unanswered -= 1;
    match reply {
        Ok(result) => run.failed.extend(result.failed),
        Err(error) => {
            run.failed.extend(asked);
            run.error.get_or_insert(error);
        }
    }

    let (failed, total) = (run.failed.len(), run.keys.len());
    let describe = || format!("{failed} of {total} conversations could not be updated.");
    let outcome = if failed == earlier {
        Outcome::Confirmed
    } else if failed < total {
        Outcome::Partial {
            message: run.failure.to_owned(),
            description: describe(),
        }
    } else {
        Outcome::Failed(match &run.error {
            Some(error) => Failure {
                message: error.message().to_owned(),
                ..Failure::default()
            },
            None => Failure {
                message: run.failure.to_owned(),
                description: Some(describe()),
                ..Failure::default()
            },
        })
    };
    let win = run.win;
    let closes = run.closes && failed < total;

    match run.feedback {
        Feedback::Offer(offer) => undo::settle(ui, win, offer, outcome, tx),
        Feedback::Toast(toast) => report(ui, win, Some(toast), outcome, tx),
        Feedback::Inline => report(ui, win, None, outcome, tx),
    }
    if closes {
        reader::close(ui, win, tx);
    }
}

/// A failure takes the place of the toast that said it was done.
fn report(ui: &mut Ui, win: WindowId, toast: Option<ToastId>, outcome: Outcome, tx: &mut Tx) {
    let (message, description) = match outcome {
        Outcome::Confirmed | Outcome::Done { .. } => return,
        Outcome::Partial {
            message,
            description,
        } => (message, Some(description)),
        Outcome::Failed(failure) => (failure.message, failure.description),
    };
    let mut error = Toast::new(ToastKind::Error, message);
    if let Some(description) = description {
        error = error.description(description);
    }
    undo::amend(ui, win, toast, error, tx);
}

// ---------------------------------------------------------------- Undo

fn take_back(ui: &mut Ui, number: u64, tx: &mut Tx) {
    let Some(run) = ui.runs.open.get(&number) else {
        return;
    };
    let (Some(reversal), Feedback::Offer(offer)) = (run.reversal.clone(), &run.feedback) else {
        return;
    };
    let (win, offer) = (run.win, *offer);
    // What failed has been reported, and nothing is there to take back.
    let failed: HashSet<&ThreadKey> = run.failed.iter().collect();
    let threads: Vec<_> = run
        .keys
        .iter()
        .filter(|key| !failed.contains(key))
        .cloned()
        .collect();
    if threads.is_empty() {
        undo::undone(ui, win, offer, Ok(()), tx);
        return;
    }
    let parts = begin(ui, &threads, &reversal.change);
    mailbox::refresh(ui, tx);

    for (pending, threads) in parts {
        let request = BulkRequest {
            is_undo: true,
            operation: reversal.change.operation(),
            threads,
        };
        ui.ask(
            win,
            |service, done| service.bulk_mutate_threads(request, done),
            move |ui, reply: Reply<BulkResult>, tx| {
                settle(ui, pending, &reply, tx);
                let result = reply.and_then(|result| match result.failed.len() {
                    0 => Ok(()),
                    failed => Err(UserError::new(format!(
                        "Could not undo for {}",
                        count(failed)
                    ))),
                });
                let result = result.map_err(|error| error.message().to_owned());
                undo::undone(ui, win, offer, result, tx);
            },
        );
    }
}

/// The cache speaks for these conversations again. What that moves in the list travels there.
fn settle(ui: &mut Ui, pending: PendingId, reply: &Reply<BulkResult>, tx: &mut Tx) {
    let changed = reply
        .as_ref()
        .map_or(&[][..], |result| result.succeeded.as_slice());
    ui.data.pending.settle(pending, changed);
    tx.animated();
    mailbox::refresh(ui, tx);
}

#[cfg(test)]
mod tests;
