//! One conversation, over the mailbox or in its own window. The same code serves both, so everything
//! takes the window.
//!
//! It opens and closes a conversation. What follows is `mailbox`'s: which row gets the keyboard, and
//! which conversation is next. Actions on it are `mailbox::actions`, which close it by themselves; the
//! reply area is `reply`, whose state lives in [`State`].
//!
//! - [`load`]: reading the conversation, and keeping it current
//! - [`conversation`]: which messages are expanded, and which one is selected
//! - [`bodies`]: the web views, what they show and whether images load
//! - [`commands`]: what the buttons and keys do
//! - [`summary`]: what AI has to say about the conversation
//! - [`skeleton`]: what stands there while it loads
//! - [`view`], [`header`], [`message`] and the rest: how it looks
//!
//! ## Messages are native views
//!
//! A message is drawn by WebKit, in a view that lies under what Rune draws: menus and popovers come
//! over it as over anything else. A dialog is another matter, since it blurs what is behind it and
//! Rune can blur only its own drawing. [`covered_changed`] therefore puts a picture in the place of
//! each message while something covers the window.

pub(crate) mod address;
pub(crate) mod ahead;
pub(crate) mod attachments;
mod bodies;
mod body_view;
mod commands;
mod conversation;
mod forwarded;
mod header;
mod icon_button;
mod images_notice;
mod load;
mod logo;
mod message;
mod message_actions;
mod participants;
mod quotes;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod skeleton;
mod summary;
#[cfg(test)]
mod tests;
mod view;

pub use forwarded::forwarded_message;
pub use header::titlebar_actions;

use crate::hotkeys::Command;
use crate::preview::classic_bar::ClassicBar;
use crate::ui::Ui;
use crate::windows::{self, MAIN, WindowId};
use crate::{mailbox, reply};
use kisa_contracts::{
    AccountId, MailThread, MessageId, ThreadId, ThreadKey, ThreadListChange, ThreadSummary,
};
use kisa_kit::Look;
use kisa_kit::scroll_fade::EdgeFades;
use kisa_kit::ui::scroll_area::ScrollBar;
use rune::{Cx, El, Image, Tx};
use std::collections::HashMap;
use std::rc::Rc;

pub struct State {
    key: ThreadKey,
    /// Nobody has opened it yet. See [`ahead`].
    is_ahead: bool,
    /// `None` until it is loaded.
    pub(crate) thread: Option<MailThread>,
    /// What the list it was opened from knows of it, until then.
    pub(crate) glimpse: Option<Rc<ThreadSummary>>,
    pub reply: reply::State,
    is_covered: bool,
    /// Tells this conversation from the same one opened again. Answers for another are dropped.
    opening: u64,
    loading: load::Loading,
    conversation: conversation::Conversation,
    bodies: bodies::Bodies,
    /// The senders' logos.
    pictures: HashMap<MessageId, Image>,
    /// The file being opened or saved. One at a time.
    attachment: Option<attachments::Opening>,
    quote_fades: HashMap<MessageId, EdgeFades>,
    /// The visible part of the page, in the window.
    pub(crate) viewport: [f32; 4],
    /// How much of its top is taken by what stays there.
    stuck_height: f32,
    bar: ScrollBar,
    classic_bar: ClassicBar,
}

impl State {
    pub(crate) fn new(key: ThreadKey) -> Self {
        Self {
            key,
            is_ahead: false,
            thread: None,
            glimpse: None,
            reply: reply::State::default(),
            is_covered: false,
            opening: bodies::next_number(),
            loading: load::Loading::default(),
            conversation: conversation::Conversation::default(),
            bodies: bodies::Bodies::default(),
            pictures: HashMap::new(),
            attachment: None,
            quote_fades: HashMap::new(),
            viewport: [0.0; 4],
            stuck_height: 0.0,
            bar: ScrollBar::default(),
            classic_bar: ClassicBar::default(),
        }
    }

    /// What `Ui::reader_mut` answers once the conversation has closed.
    pub(crate) fn spare() -> Self {
        let none = "closed";
        let account_id = AccountId::new(none).unwrap_or_else(|_| unreachable!("not empty"));
        let thread_id = ThreadId::new(none).unwrap_or_else(|_| unreachable!("not empty"));
        Self::new(ThreadKey {
            account_id,
            thread_id,
        })
    }

    pub fn key(&self) -> &ThreadKey {
        &self.key
    }

    /// What it is about, as soon as that is known.
    pub fn subject(&self) -> Option<&str> {
        let loaded = self.thread.as_ref().map(|thread| &*thread.subject);
        loaded.or_else(|| Some(&*self.glimpse.as_ref()?.subject))
    }

    /// The conversation as the engine sent it. For its labels and places ask
    /// `ui.data.pending.open_thread`, which lays the changes under way over them.
    pub fn thread(&self) -> Option<&MailThread> {
        self.thread.as_ref()
    }

    fn message_ids(&self) -> Vec<MessageId> {
        let messages = self.thread.iter().flat_map(|thread| &thread.messages);
        messages.map(|message| message.id.clone()).collect()
    }

    /// Whether pictures stand in for the messages now.
    pub fn is_covered(&self) -> bool {
        self.is_covered
    }

    /// Notes whether the window is covered, and answers whether that is new.
    pub(crate) fn cover(&mut self, is_covered: bool) -> bool {
        std::mem::replace(&mut self.is_covered, is_covered) != is_covered
    }
}

/// Shows a conversation over the mailbox, in place of one that may be open. Everybody else calls
/// `mailbox::open`, which heeds the user's setting and keeps the selected row in step.
pub(crate) fn open(ui: &mut Ui, key: ThreadKey, tx: &mut Tx) {
    if ui.main().reader.is_some() {
        closing(ui, MAIN, tx);
    }
    let state = ahead::take(ui, &key);
    let mut state = state.unwrap_or_else(|| Box::new(State::new(key)));
    state.glimpse = mailbox::listed(ui, &state.key);
    ui.main_mut().reader = Some(state);
    opened(ui, MAIN, tx);
}

/// Closes the conversation a window shows: back to the list, or the window with it. Escape, Back and
/// an action that takes the conversation away do it.
pub fn close(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    if win != MAIN {
        windows::close(ui, win, tx);
        return;
    }
    if ui.main().reader.is_none() {
        return;
    }
    closing(ui, win, tx);
    ui.main_mut().reader = None;
    ui.window_mut(win).hotkeys.message_focused = false;
    mailbox::focus_selected(ui, tx);
}

/// Opens the conversation in a window of its own and closes it here once that worked.
pub fn pop_out(ui: &mut Ui, tx: &mut Tx) {
    let Some(key) = ui.reader(MAIN).map(|reader| reader.key().clone()) else {
        return;
    };
    // The window loads the reply's draft, so it has to be saved by then.
    reply::closing(ui, MAIN, tx);
    let opened = key.clone();
    ui.ask(
        MAIN,
        |service, done| service.open_thread_window(key, done),
        move |ui, reply, tx| match reply {
            Err(error) => ui.show_error(MAIN, error.message(), tx),
            // Another one may be open by now.
            Ok(())
                if ui
                    .reader(MAIN)
                    .is_some_and(|reader| *reader.key() == opened) =>
            {
                close(ui, MAIN, tx);
            }
            Ok(()) => {}
        },
    );
}

/// Before the state of an open conversation goes, whichever way it goes.
pub(crate) fn closing(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    reply::closing(ui, win, tx);
}

/// Gets WebKit ready for messages in the colours they will most likely have.
pub(crate) fn prepare(ui: &Ui) {
    let is_dark = ui.is_dark.get();
    kisa_webview::prepare(if is_dark {
        kisa_webview::Appearance::Dark
    } else {
        kisa_webview::Appearance::Light
    });
}

/// The conversation has just opened in this window.
pub(crate) fn opened(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    // What had the keyboard goes away. Left to itself, Rune would pass it to a neighbour, with a
    // ring and a tooltip nobody asked for.
    tx.blur();
    // Before the first message comes, so that it finds WebKit awake.
    prepare(ui);
    load::load(ui, win);
}

pub(crate) use load::is_changed;

/// The engine changed rows.
pub(crate) fn threads_changed(
    ui: &mut Ui,
    win: WindowId,
    changes: &[ThreadListChange],
    _tx: &mut Tx,
) {
    load::threads_changed(ui, win, changes);
}

/// Something now covers the window, or no longer does.
pub(crate) fn covered_changed(ui: &mut Ui, win: WindowId, is_covered: bool, _tx: &mut Tx) {
    if ui.reader(win).is_some() {
        bodies::cover(ui, win, is_covered);
    }
}

/// Gives the keyboard to the selected message, as when the reply under it closes.
pub fn focus_selected(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    message::focus_selected(ui, win, tx);
}

/// The conversation: header, messages, reply area. Goes into the content column of the main window
/// and, from [`window`], fills a conversation window.
pub fn view(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    view::view(ui, win, look, cx, layer)
}

/// Everything in a conversation window, under the strip that moves it.
pub fn window(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    view(ui, win, look, cx, layer)
}

/// The `Thread…` commands, but for Next and Previous conversation, which are `mailbox`'s.
pub(crate) fn enabled(ui: &Ui, win: WindowId, command: Command) -> bool {
    commands::enabled(ui, win, command)
}

pub(crate) fn run(ui: &mut Ui, win: WindowId, command: Command, tx: &mut Tx) {
    commands::run(ui, win, command, tx);
}
