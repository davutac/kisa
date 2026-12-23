//! Everything that changes mail: from a row, a selection, an open conversation, a menu or a key.
//!
//! An action shows at once, in every window, through `data::pending`. The engine then changes the
//! server and the cache, and the pending change is dropped when it answers, so a refusal puts back what
//! the cache still has. The toast appears with the change, and a failure amends it.
//!
//! Undo waits for the answer and reverses only the conversations that changed, so that it never sends
//! the inverse of something that did not happen.

use super::plans::{Plan, Reversal, plan};
use crate::data::pending::PendingId;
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
use std::collections::BTreeMap;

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
    answer: Option<Answer>,
    /// Undo was pressed before the answer. This is its change on screen meanwhile.
    undoing: Option<PendingId>,
}

enum Feedback {
    Offer(OfferId),
    Toast(ToastId),
    /// The control shows success itself.
    Inline,
}

enum Answer {
    Failed,
    /// The conversations that changed: at least one.
    Done(Vec<ThreadKey>),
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
    let pending = ui.data.pending.begin(keys.iter().cloned(), change.clone());
    mailbox::refresh(ui, tx);

    forget_finished(ui);
    ui.runs.issued += 1;
    let number = ui.runs.issued;
    let then = move |ui: &mut Ui, reply, tx: &mut Tx| {
        settle(ui, pending, tx);
        answered(ui, number, reply, tx);
    };
    match threads {
        Threads::One(key) => {
            let changed = key.clone();
            ui.ask(
                win,
                |service, done| send_one(service, action, key, done),
                move |ui, reply, tx| {
                    let reply = reply.map(|()| BulkResult {
                        failed: Vec::new(),
                        succeeded: vec![changed],
                    });
                    then(ui, reply, tx);
                },
            );
        }
        Threads::Selection(threads) => {
            let request = BulkRequest {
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
            answer: None,
            undoing: None,
        },
    );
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
        run.answer.is_none()
            || matches!(run.feedback, Feedback::Offer(offer)
                if ui.window(run.win).is_some_and(|window| window.undo.offers(offer)))
    });
    ui.runs.open = open;
}

fn answered(ui: &mut Ui, number: u64, reply: Reply<BulkResult>, tx: &mut Tx) {
    let Some(run) = ui.runs.open.get_mut(&number) else {
        return;
    };
    let total = run.keys.len();
    let describe =
        |failed: usize| format!("{failed} of {total} conversations could not be updated.");
    let failed = |message: String, description| {
        (
            Answer::Failed,
            Outcome::Failed(Failure {
                message,
                description,
                ..Failure::default()
            }),
        )
    };
    let (answer, outcome) = match reply {
        Err(error) => failed(error.message().to_owned(), None),
        Ok(result) if result.succeeded.is_empty() => {
            failed(run.failure.to_owned(), Some(describe(result.failed.len())))
        }
        Ok(result) => {
            let outcome = if result.failed.is_empty() {
                Outcome::Confirmed
            } else {
                Outcome::Partial {
                    message: run.failure.to_owned(),
                    description: describe(result.failed.len()),
                }
            };
            (Answer::Done(result.succeeded), outcome)
        }
    };
    let win = run.win;
    let closes = run.closes && matches!(answer, Answer::Done(_));
    let undoing = run.undoing.take();
    run.answer = Some(answer);

    match run.feedback {
        Feedback::Offer(offer) => undo::settle(ui, win, offer, outcome, tx),
        Feedback::Toast(toast) => report(ui, win, Some(toast), outcome, tx),
        Feedback::Inline => report(ui, win, None, outcome, tx),
    }
    if let Some(pending) = undoing {
        reverse(ui, number, pending, tx);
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
    let Some(run) = ui.runs.open.get_mut(&number) else {
        return;
    };
    let Some(reversal) = &run.reversal else {
        return;
    };
    // Before the answer all of them show as restored, after it only those that changed.
    let (keys, is_answered) = match &run.answer {
        None => (run.keys.clone(), false),
        Some(Answer::Done(changed)) => (changed.clone(), true),
        Some(Answer::Failed) => (Vec::new(), true),
    };
    let pending = ui.data.pending.begin(keys, reversal.change.clone());
    if !is_answered {
        run.undoing = Some(pending);
    }
    mailbox::refresh(ui, tx);
    if is_answered {
        reverse(ui, number, pending, tx);
    }
}

/// The cache speaks for these conversations again. What that moves in the list travels there.
fn settle(ui: &mut Ui, pending: PendingId, tx: &mut Tx) {
    ui.data.pending.settle(pending);
    tx.animated();
    mailbox::refresh(ui, tx);
}

/// Sends the inverse, now that it is known what changed.
fn reverse(ui: &mut Ui, number: u64, pending: PendingId, tx: &mut Tx) {
    let Some(Run {
        win,
        reversal: Some(reversal),
        feedback: Feedback::Offer(offer),
        answer: Some(answer),
        ..
    }) = ui.runs.open.remove(&number)
    else {
        settle(ui, pending, tx);
        return;
    };
    let threads = match answer {
        // The failure has been reported, and nothing is there to take back.
        Answer::Failed => {
            settle(ui, pending, tx);
            undo::undone(ui, win, offer, Ok(()), tx);
            return;
        }
        Answer::Done(changed) => changed,
    };
    let request = BulkRequest {
        operation: reversal.change.operation(),
        threads,
    };
    ui.ask(
        win,
        |service, done| service.bulk_mutate_threads(request, done),
        move |ui, reply: Reply<BulkResult>, tx| {
            settle(ui, pending, tx);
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

#[cfg(test)]
mod tests;
