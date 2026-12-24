//! What the mailbox's keys and the selection bar do. Both ask here, so that a button is there exactly
//! when its key works.

use super::actions::{Action, act, confirm_delete_forever};
use super::availability::{
    bulk_destructive_action, bulk_star_target, can_archive, can_report_spam, can_star,
    destructive_action,
};
use super::selection::{self, checked, current};
use super::{Where, feed, neighbor, open, reload};
use crate::data::label_names::{STARRED, has};
use crate::hotkeys::Command;
use crate::nav::Direction;
use crate::search;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{Mailbox, MailboxPlace, ThreadKey, ThreadSummary};
use kisa_shared::places::is_listed_in;
use rune::Tx;
use std::rc::Rc;

/// What a command acts on: the ticked rows, or the current one while none is ticked.
pub(super) enum Targets {
    Checked(Vec<Rc<ThreadSummary>>),
    Current(Rc<ThreadSummary>),
}

impl Targets {
    pub fn of(ui: &Ui) -> Option<Self> {
        let checked = checked(ui);
        if checked.is_empty() {
            current(ui).map(Self::Current)
        } else {
            Some(Self::Checked(checked))
        }
    }

    fn threads(&self) -> &[Rc<ThreadSummary>] {
        match self {
            Self::Checked(threads) => threads,
            Self::Current(thread) => std::slice::from_ref(thread),
        }
    }

    /// The conversations it would change. Only those are sent, so that Undo returns only them.
    fn that(&self, is_target: impl Fn(&ThreadSummary) -> bool) -> Vec<Rc<ThreadSummary>> {
        let threads = self.threads().iter();
        threads
            .filter(|thread| is_target(thread))
            .cloned()
            .collect()
    }

    /// What a command would do now, and to which conversations.
    pub fn action(&self, command: Command) -> Option<(Action, Vec<Rc<ThreadSummary>>)> {
        let unread = |is_unread: bool| {
            let threads = self.that(|thread| thread.is_unread != is_unread);
            (Action::SetUnread(is_unread), threads)
        };
        let all = |action| (action, self.threads().to_vec());
        let (action, threads) = match command {
            Command::MailboxArchiveThread => (
                Action::Archive,
                self.that(|thread| can_archive(&thread.places)),
            ),
            Command::MailboxMarkRead => unread(false),
            Command::MailboxMarkUnread => unread(true),
            Command::MailboxToggleThreadRead => {
                let has_unread = self.threads().iter().any(|thread| thread.is_unread);
                unread(!has_unread)
            }
            Command::MailboxToggleThreadStar => {
                let threads = self.that(|thread| can_star(&thread.places));
                let is_starred = match self {
                    Self::Checked(_) => bulk_star_target(&owned(&threads)),
                    Self::Current(thread) => !has(&thread.labels, STARRED),
                };
                (Action::SetStarred(is_starred), threads)
            }
            Command::MailboxNotSpam => {
                let spam = MailboxPlace::System(Mailbox::Spam);
                let threads = self.threads().iter();
                if !threads
                    .clone()
                    .all(|thread| is_listed_in(&thread.places, &spam))
                {
                    return None;
                }
                all(Action::NotSpam)
            }
            Command::MailboxReportSpam => {
                let may = match self {
                    Self::Checked(_) => self.removal() == Some(Action::Trash),
                    Self::Current(thread) => can_report_spam(&thread.places),
                };
                if !may {
                    return None;
                }
                all(Action::ReportSpam)
            }
            Command::MailboxTrashThread => all(self.removal()?),
            _ => return None,
        };
        (!threads.is_empty()).then_some((action, threads))
    }

    /// Trash, or Delete forever where that is what is left. A selection of both kinds has neither.
    pub fn removal(&self) -> Option<Action> {
        match self {
            Self::Checked(threads) => bulk_destructive_action(&owned(threads)),
            Self::Current(thread) => Some(destructive_action(&thread.places)),
        }
    }
}

fn owned(threads: &[Rc<ThreadSummary>]) -> Vec<ThreadSummary> {
    threads.iter().map(|thread| (**thread).clone()).collect()
}

fn act_on_targets(ui: &mut Ui, command: Command, tx: &mut Tx) {
    let Some(targets) = Targets::of(ui) else {
        return;
    };
    let Some((action, threads)) = targets.action(command) else {
        return;
    };
    match targets {
        Targets::Current(thread) => act_on_row(ui, action, &thread, tx),
        Targets::Checked(_) => {
            let keys: Vec<ThreadKey> = threads.iter().map(|thread| thread.key()).collect();
            if action == Action::DeleteForever {
                confirm_delete_forever(ui, MAIN, keys, "");
            } else {
                act(ui, MAIN, action, keys, tx);
            }
        }
    }
}

/// Does something to one row, as its buttons and the keys do.
pub(super) fn act_on_row(ui: &mut Ui, action: Action, thread: &ThreadSummary, tx: &mut Tx) {
    if action == Action::DeleteForever {
        confirm_delete_forever(ui, MAIN, thread.key(), &thread.subject);
    } else {
        act(ui, MAIN, action, thread.key(), tx);
    }
}

/// Reads what failed again, or everything.
pub(super) fn retry(ui: &mut Ui, tx: &mut Tx) {
    if search::shows_results(ui) {
        search::retry(ui, tx);
    } else if ui.main().mailbox.feed.is_next_failed() {
        feed::read_next(ui);
    } else {
        reload(ui, tx);
    }
}

fn is_loading(ui: &Ui) -> bool {
    if search::shows_results(ui) {
        search::is_loading(ui)
    } else {
        ui.main().mailbox.feed.is_loading()
    }
}

/// The `Mailbox…` commands, and Next and Previous conversation. A command for the ticked rows, or for
/// the current one when none is ticked, is enabled as [`availability`](super::availability) says.
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    let state = &ui.main().mailbox;
    match command {
        Command::ThreadNextConversation => neighbor(ui, Direction::Forward).is_some(),
        Command::ThreadPreviousConversation => neighbor(ui, Direction::Back).is_some(),
        Command::MailboxNextThread | Command::MailboxPreviousThread | Command::MailboxSelectAll => {
            !state.list.is_empty()
        }
        Command::MailboxToggleThreadSelection => current(ui).is_some(),
        Command::MailboxOpenThread | Command::MailboxPopout => {
            state.checked.is_empty() && current(ui).is_some()
        }
        Command::MailboxClearSelection => true,
        Command::MailboxManageLabels => !state.checked.is_empty() && !state.label_menu.is_open(),
        Command::MailboxReload => !is_loading(ui),
        command => Targets::of(ui).is_some_and(|targets| targets.action(command).is_some()),
    }
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    match command {
        Command::ThreadNextConversation => super::move_conversation(ui, Direction::Forward, tx),
        Command::ThreadPreviousConversation => super::move_conversation(ui, Direction::Back, tx),
        Command::MailboxNextThread => selection::step(ui, Direction::Forward, tx),
        Command::MailboxPreviousThread => selection::step(ui, Direction::Back, tx),
        Command::MailboxSelectAll => selection::select_all(ui, tx),
        Command::MailboxClearSelection => selection::clear(ui, tx),
        Command::MailboxManageLabels => {
            ui.main_mut().mailbox.label_menu.open();
            tx.focus_when_shown(super::labels::first_item(ui), true);
        }
        Command::MailboxReload => retry(ui, tx),
        Command::MailboxToggleThreadSelection
        | Command::MailboxOpenThread
        | Command::MailboxPopout => {
            let Some(key) = current(ui).map(|thread| thread.key()) else {
                return;
            };
            match command {
                Command::MailboxOpenThread => open(ui, key, Where::Preferred, tx),
                Command::MailboxPopout => open(ui, key, Where::Window, tx),
                _ => selection::toggle(ui, &key),
            }
        }
        command => act_on_targets(ui, command, tx),
    }
}
