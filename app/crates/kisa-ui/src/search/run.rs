//! Asking the index. The bar and the results each keep one search, and what it found stays on screen
//! until the next answer lands, so that a list refines instead of blinking.

use super::State;
use crate::mailbox::{self, latest};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    Reply, SearchRequest, SearchResults, SenderSuggestion, SenderSuggestionRequest,
    ThreadListChange, ThreadSummary,
};
use rune::Tx;
use std::rc::Rc;
use std::time::Duration;

/// The index is on this machine, so this only has to outrun the keyboard.
const TYPING: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Bar,
    Results,
}

/// One search and what it found. `Q` is what is asked and `A` what each answer adds.
struct Asked<Q> {
    /// What is wanted now. `None` while there is nothing to ask.
    wanted: Option<Q>,
    /// What the answer at hand is to.
    answered: Option<Q>,
    /// Answers to an older question are not used.
    turn: u64,
}

impl<Q> Default for Asked<Q> {
    fn default() -> Self {
        Self {
            wanted: None,
            answered: None,
            turn: 0,
        }
    }
}

impl<Q: PartialEq> Asked<Q> {
    fn is_answered(&self) -> bool {
        self.wanted == self.answered
    }
}

#[derive(Default)]
pub(super) struct Found {
    asked: Asked<SearchRequest>,
    threads: Vec<Rc<ThreadSummary>>,
    has_more: bool,
    error: Option<String>,
}

impl Found {
    pub fn threads(&self) -> &[Rc<ThreadSummary>] {
        if self.asked.wanted.is_some() {
            &self.threads
        } else {
            &[]
        }
    }

    pub fn has_more(&self) -> bool {
        self.asked.wanted.is_some() && self.has_more
    }

    pub fn is_loading(&self) -> bool {
        self.asked.wanted.is_some() && !self.asked.is_answered()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref().filter(|_| self.asked.is_answered())
    }
}

#[derive(Default)]
pub(super) struct Senders {
    asked: Asked<SenderSuggestionRequest>,
    senders: Vec<SenderSuggestion>,
}

impl Senders {
    /// Nothing while they are looked up: names for another word would mislead.
    pub fn get(&self) -> &[SenderSuggestion] {
        if self.asked.wanted.is_some() && self.asked.is_answered() {
            &self.senders
        } else {
            &[]
        }
    }
}

fn found(state: &mut State, which: Which) -> &mut Found {
    match which {
        Which::Bar => &mut state.bar.found,
        Which::Results => &mut state.results,
    }
}

/// Searches for this instead, or for nothing.
pub(super) fn search(ui: &mut Ui, which: Which, request: Option<SearchRequest>) {
    let found = found(&mut ui.main_mut().search, which);
    if found.asked.wanted == request {
        return;
    }
    found.asked.wanted = request;
    start(ui, which);
}

/// Forgets what was found and asks again.
pub(super) fn retry(ui: &mut Ui, which: Which) {
    let found = found(&mut ui.main_mut().search, which);
    found.threads.clear();
    found.has_more = false;
    found.error = None;
    found.asked.answered = None;
    start(ui, which);
}

fn start(ui: &mut Ui, which: Which) {
    let state = &mut ui.main_mut().search;
    state.turns += 1;
    let turn = state.turns;
    let found = found(state, which);
    found.asked.turn = turn;
    if found.asked.wanted.is_none() {
        return;
    }
    ui.after(MAIN, TYPING, move |ui, tx| {
        tx.live_only();
        let asked = &self::found(&mut ui.main_mut().search, which).asked;
        let Some(request) = asked.wanted.clone().filter(|_| asked.turn == turn) else {
            return;
        };
        ui.ask(
            MAIN,
            |service, done| service.search_mail(request, done),
            move |ui, reply, tx| answered(ui, which, turn, reply, tx),
        );
    });
}

fn answered(ui: &mut Ui, which: Which, turn: u64, reply: Reply<SearchResults>, tx: &mut Tx) {
    let found = found(&mut ui.main_mut().search, which);
    if found.asked.turn != turn {
        return;
    }
    // The same search over again: what came or went is seen to do so.
    let is_repeat = found.asked.is_answered() && !found.threads.is_empty();
    found.asked.answered.clone_from(&found.asked.wanted);
    let (results, error) = match reply {
        Ok(results) => (results, None),
        Err(error) => (SearchResults::default(), Some(error.message().to_owned())),
    };
    let mentioned = results
        .threads
        .iter()
        .map(|thread| (thread.account_id.clone(), thread.labels.clone()))
        .collect();
    found.has_more = results.has_more;
    found.error = error;
    found.threads = results.threads.into_iter().map(Rc::new).collect();
    if which == Which::Results {
        mailbox::ensure_labels(ui, mentioned);
        if is_repeat {
            tx.animated();
        }
        mailbox::refresh(ui, tx);
    }
}

/// Rows already found take the engine's changes at once, so that a finished action does not flash back
/// to its old state. Then the search runs again, for mail that it should find now.
pub(super) fn threads_changed(
    ui: &mut Ui,
    which: Which,
    changes: &[ThreadListChange],
    tx: &mut Tx,
) -> bool {
    let found = found(&mut ui.main_mut().search, which);
    let Some(request) = &found.asked.wanted else {
        return false;
    };
    let latest = latest(changes, &request.account_ids);
    if latest.is_empty() {
        return false;
    }
    found.threads = std::mem::take(&mut found.threads)
        .into_iter()
        .filter_map(|thread| match latest.get(&thread.key()) {
            None => Some(thread),
            Some(now) => now.map(|now| Rc::new(now.clone())),
        })
        .collect();
    start(ui, which);
    if which == Which::Results {
        tx.animated();
        mailbox::refresh(ui, tx);
    }
    true
}

/// Looks up addresses to complete `from:` or `to:` with, or none.
pub(super) fn suggest(ui: &mut Ui, request: Option<SenderSuggestionRequest>) {
    let state = &mut ui.main_mut().search;
    let asked = &mut state.bar.senders.asked;
    if asked.wanted == request {
        return;
    }
    state.turns += 1;
    let turn = state.turns;
    let is_none = request.is_none();
    asked.wanted = request;
    asked.turn = turn;
    if is_none {
        return;
    }
    ui.after(MAIN, TYPING, move |ui, tx| {
        tx.live_only();
        let asked = &ui.main().search.bar.senders.asked;
        let Some(request) = asked.wanted.clone().filter(|_| asked.turn == turn) else {
            return;
        };
        ui.ask(
            MAIN,
            |service, done| service.list_senders(request, done),
            move |ui, reply, _| {
                let senders = &mut ui.main_mut().search.bar.senders;
                if senders.asked.turn == turn {
                    senders.asked.answered.clone_from(&senders.asked.wanted);
                    senders.senders = reply.unwrap_or_default();
                }
            },
        );
    });
}
