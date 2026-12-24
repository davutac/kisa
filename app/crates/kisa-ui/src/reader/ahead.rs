//! Conversations made ready before they are opened, so that opening one shows it at once.
//!
//! Resting the pointer on a row, moving to it with the keyboard, or going from one conversation to
//! the next says which one is likely to be opened. [`expect`] is told of it. If that still holds a
//! moment later the conversation is read from the cache, and the message that will be open is laid out
//! in a web view nobody sees. [`take`] hands all of that to the reader, which then loads the
//! conversation as it always does.
//!
//! Nobody may learn of a conversation that is only expected. It is read with `peek_thread`, which
//! contacts no server and leaves it unread, and its messages load no images from the network, not even
//! those of a trusted sender: `bodies::allows_images` sees to that.
//!
//! An expected conversation is a [`State`] like that of an open one. What its web views report finds it
//! through [`within`].

use super::{State, bodies, load, message, prepare};
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{MailThread, Reply, ThreadKey, ThreadListChange};
use kisa_html::ColorScheme;
use rune::Tx;
use std::cell::Cell;
use std::time::Duration;

/// How long the pointer or the keyboard has to stay on a row. Shorter stays are on the way elsewhere.
pub const DWELL: Duration = Duration::from_millis(60);
/// The same for the conversation after the open one, which has to come up first.
pub const AFTERWARDS: Duration = Duration::from_millis(400);
/// How many are kept. Each may have a process of its own for its message.
const MOST: usize = 2;

#[derive(Default)]
pub struct Ahead {
    /// The one expected now, and a number to tell this time from the last.
    wanted: Option<(u64, ThreadKey)>,
    /// The latest last.
    ready: Vec<Box<State>>,
    /// What a scroll bar beside the messages takes of their width.
    pub lane: Cell<f32>,
}

#[cfg(test)]
impl Ahead {
    pub(super) fn opening_of(&self, key: &ThreadKey) -> Option<u64> {
        let state = self.ready.iter().find(|state| state.key == *key)?;
        Some(state.opening)
    }
}

/// The user seems about to open this conversation, or none any more.
pub fn expect(ui: &mut Ui, key: Option<&ThreadKey>, after: Duration) {
    let opens_here = !ui.data.app_settings.get().open_threads_in_new_windows;
    let is_open = |key: &ThreadKey| ui.reader(MAIN).is_some_and(|reader| reader.key == *key);
    let key = key.filter(|key| opens_here && !is_open(key)).cloned();
    let ahead = &mut ui.main_mut().ahead;
    if let Some(at) = ahead
        .ready
        .iter()
        .position(|state| Some(&state.key) == key.as_ref())
    {
        ahead.wanted = None;
        let state = ahead.ready.remove(at);
        ahead.ready.push(state);
        return;
    }
    let number = bodies::next_number();
    ahead.wanted = key.map(|key| (number, key));
    if ahead.wanted.is_some() {
        ui.after(MAIN, after, move |ui, tx| {
            tx.live_only();
            read(ui, number);
        });
    }
}

/// The conversation expected under this number, unless something else is by now.
fn wanted(ui: &Ui, number: u64) -> Option<ThreadKey> {
    let wanted = ui.main().ahead.wanted.as_ref();
    wanted
        .filter(|(latest, _)| *latest == number)
        .map(|(_, key)| key.clone())
}

fn read(ui: &mut Ui, number: u64) {
    let Some(key) = wanted(ui, number) else {
        return;
    };
    prepare(ui);
    ui.ask(
        MAIN,
        |service, done| service.peek_thread(key, done),
        move |ui, reply, tx| {
            came(ui, number, reply, tx);
            tx.live_only();
        },
    );
}

fn came(ui: &mut Ui, number: u64, reply: Reply<Option<MailThread>>, tx: &mut Tx) {
    let Some(key) = wanted(ui, number) else {
        return;
    };
    ui.main_mut().ahead.wanted = None;
    // A failure is told when it is opened, if there still is one.
    let Ok(Some(thread)) = reply else {
        return;
    };
    let Some(latest) = thread.messages.last().map(|message| message.id.clone()) else {
        return;
    };
    let scheme = if ui.is_dark.get() {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    };
    let width = width(ui);
    let mut state = Box::new(State::new(key));
    state.is_ahead = true;
    state.bodies.expect(&latest, width, scheme);
    let opening = state.opening;
    let ready = &mut ui.main_mut().ahead.ready;
    if ready.len() >= MOST {
        ready.remove(0);
    }
    ready.push(state);
    within(ui, MAIN, opening, tx, |ui, tx| {
        load::put(ui, MAIN, thread, tx);
    });
}

/// How wide a message will be. The list has the place of the conversation before it opens.
fn width(ui: &Ui) -> f32 {
    if let Some(reader) = ui.reader(MAIN) {
        return reader.bodies.width();
    }
    let main = ui.main();
    (main.mailbox.width() - 2.0 * message::SIDE - main.ahead.lane.get()).max(0.0)
}

/// The conversation as far as it is ready, for the reader to show.
pub(super) fn take(ui: &mut Ui, key: &ThreadKey) -> Option<Box<State>> {
    let ahead = &mut ui.main_mut().ahead;
    ahead.wanted = None;
    let at = ahead.ready.iter().position(|state| state.key == *key)?;
    let mut state = ahead.ready.remove(at);
    state.is_ahead = false;
    state.bodies.shown();
    Some(state)
}

/// Runs `act` with the conversation of this `opening` as the one in the window. That is what it is, or
/// it is expected there and stands in the reader's place meanwhile, or it has gone and nothing runs.
pub(super) fn within(
    ui: &mut Ui,
    win: WindowId,
    opening: u64,
    tx: &mut Tx,
    act: impl FnOnce(&mut Ui, &mut Tx),
) {
    if ui
        .reader(win)
        .is_some_and(|reader| reader.opening == opening)
    {
        act(ui, tx);
        return;
    }
    let main = ui.main_mut();
    let mut ready = main.ahead.ready.iter();
    let at = ready.position(|state| win == MAIN && state.opening == opening);
    if let Some(at) = at {
        let state = main.ahead.ready.remove(at);
        let shown = main.reader.replace(state);
        act(ui, tx);
        let main = ui.main_mut();
        if let Some(state) = std::mem::replace(&mut main.reader, shown) {
            main.ahead.ready.insert(at, state);
        }
    }
    // None of it is on screen.
    tx.live_only();
}

/// The engine changed rows. What was read of them before is not worth keeping.
pub(crate) fn threads_changed(ui: &mut Ui, changes: &[ThreadListChange]) {
    let ahead = &mut ui.main_mut().ahead;
    if ahead.ready.is_empty() {
        return;
    }
    ahead.ready.retain(|state| {
        !changes.iter().any(|change| match change {
            ThreadListChange::Upsert(thread) => thread.key() == state.key,
            ThreadListChange::Remove(key) => *key == state.key,
        })
    });
}

/// Lets go of all of them: an account may have gone, or the window is not to be seen any more.
pub(crate) fn forget(ui: &mut Ui) {
    let ahead = &mut ui.main_mut().ahead;
    ahead.wanted = None;
    ahead.ready.clear();
}
