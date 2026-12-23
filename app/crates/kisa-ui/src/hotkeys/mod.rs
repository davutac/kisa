//! The product's keyboard commands. Nothing else reads a product key.
//!
//! - [`commands`]: every command, its name and its default keys
//! - [`keys`]: how a shortcut is written, shown, recorded and matched
//! - [`keymap`]: the user's own shortcuts and what clashes; `ui.keymap`
//! - [`layers`]: which commands work beside what is on screen
//! - [`groups`]: how Settings lists them
//! - [`hints`]: tooltips and the keys shown while Mod is held
//!
//! A command does its work in the module it belongs to, through that module's `run` and `enabled`.
//! Buttons call the same functions, so a button and its key never differ.
//!
//! ## How a key arrives
//!
//! [`listen`] goes on the root of a window's page and on the panel of a dialog with commands of its
//! own. Rune then settles by itself what used to need care: an open menu, popover, dialog or list is
//! modal, so the page under it hears nothing.
//!
//! - In a text field only shortcuts with Mod or Control work, and they are asked before the field, so
//!   that it does not act on them too. Escape is asked after it, since a list open at the field takes
//!   it first.
//! - Elsewhere a focused button, tab or row gets the key first. What it does not use is a shortcut.
//! - A focused message is a web view. `reader` forwards the keys that it does not need, and they work
//!   for the conversation and the window only, whatever else is open.

pub mod commands;
pub mod groups;
pub mod hints;
pub mod keymap;
pub mod keys;
pub mod layers;

pub use commands::{Command, OPEN_ACCOUNT, USE_ACCOUNT};
pub use hints::{help, hint, hints_revealed, is_pressed, mod_hint, title};
pub use keymap::{Conflict, Keymap};
pub use keys::{Platform, Recorded, record};
pub use layers::{Layer, Scope};

pub(crate) use hints::forget_hold;

use crate::nav::Page;
use crate::ui::Ui;
use crate::windows::{Kind, MAIN, WindowId};
use crate::{
    compose, mailbox, nav, reader, reply, scheduled, search, settings, shell, templates, undo,
};
use hints::Hold;
use keys::{Press, works_in_text};
pub use kisa_kit::ui::field_menu::plain_paste;
use rune::{El, Key, KeyEvent, Mods, Tx};

/// What a window's keyboard is doing.
#[derive(Default)]
pub struct State {
    hold: Hold,
    holds: u64,
    /// The page's layer has seen the key being handled, so nothing modal covers it. Rune's window
    /// hook, which comes last and hears a key with the focus nowhere, cannot tell by itself.
    page_heard: bool,
    /// A message's web view has the keyboard. `reader` sets it from the view's `FocusChanged`.
    pub message_focused: bool,
}

// ---------------------------------------------------------------- What works now

/// The topmost layer of a window, read from what it shows.
pub fn top_layer(ui: &Ui, win: WindowId) -> Option<Layer> {
    let window = ui.window(win)?;
    if window.confirms.is_open() || window.labels.is_open() {
        return Some(Layer::Blocking);
    }
    match window.kind() {
        Kind::Conversation(_) => Some(if reply::is_open(ui, win) {
            Layer::ThreadComposer
        } else {
            Layer::Thread
        }),
        Kind::Main => main_layer(ui),
        // These have no commands. Their keys are their controls'.
        Kind::Preview(_) | Kind::AccountSetup(_) | Kind::Gone => Some(Layer::Blocking),
    }
}

fn main_layer(ui: &Ui) -> Option<Layer> {
    let main = ui.main();
    if !main.gate.is_open() || settings::is_blocking(ui) || main.templates.is_picking() {
        return Some(Layer::Blocking);
    }
    if settings::is_open(ui) {
        return Some(Layer::Settings);
    }
    if search::is_open(ui) {
        return Some(Layer::Search);
    }
    match nav::page(ui) {
        Page::Compose => Some(Layer::Composer),
        Page::Scheduled if scheduled::is_editing(ui) => Some(Layer::Composer),
        Page::Scheduled => Some(Layer::Scheduled),
        Page::Templates => Some(Layer::Templates),
        Page::Mailbox if main.reader.is_none() => Some(Layer::Mailbox),
        Page::Mailbox if reply::is_open(ui, MAIN) => Some(Layer::ThreadComposer),
        Page::Mailbox => Some(Layer::Thread),
    }
}

fn is_active(ui: &Ui, win: WindowId, command: Command) -> bool {
    let is_reading = ui
        .window(win)
        .is_some_and(|window| window.hotkeys.message_focused);
    let top = top_layer(ui, win);
    let top = match top {
        Some(Layer::ThreadComposer) if is_reading => Some(Layer::Thread),
        top => top,
    };
    let scope = command.scope();
    // A conversation in its own window has no sidebar and no places to go to.
    if win != MAIN && scope == Scope::App && command != Command::AppUndo {
        return false;
    }
    scope.is_active(top)
}

/// Whether a command would do something now. Its button is disabled when not.
pub fn enabled(ui: &Ui, win: WindowId, command: Command) -> bool {
    use Command as C;
    if win != MAIN && !works_in_any_window(command) {
        return false;
    }
    match command {
        C::AppSearchMail | C::MailboxClearSearch => search::enabled(ui, command),
        C::AppToggleSidebar | C::AppAddAccount => shell::enabled(ui, command),
        C::AppOpenSettings | C::AppOpenShortcuts | C::SettingsFocusSearch => {
            settings::enabled(ui, command)
        }
        C::AppUndo => ui
            .window(win)
            .is_some_and(|window| window.undo.is_offered()),
        // They need the list beside the conversation.
        C::ThreadNextConversation | C::ThreadPreviousConversation => mailbox::enabled(ui, command),
        _ => match command.scope() {
            Scope::Always | Scope::App | Scope::Layer(Layer::Blocking) => nav::enabled(ui, command),
            Scope::Layer(Layer::Settings) => settings::enabled(ui, command),
            Scope::Layer(Layer::Search) => search::enabled(ui, command),
            Scope::Layer(Layer::Composer) => compose::enabled(ui, command),
            Scope::Layer(Layer::ThreadComposer) => reply::enabled(ui, win, command),
            Scope::Layer(Layer::Thread) => reader::enabled(ui, win, command),
            Scope::Layer(Layer::Mailbox) => mailbox::enabled(ui, command),
            Scope::Layer(Layer::Scheduled) => scheduled::enabled(ui, command),
            Scope::Layer(Layer::Templates) => templates::enabled(ui, command),
        },
    }
}

/// Runs a command, as its key, a button or a menu does. Nothing happens if it is not
/// [`enabled`].
pub fn run(ui: &mut Ui, win: WindowId, command: Command, tx: &mut Tx) {
    use Command as C;
    if !enabled(ui, win, command) {
        return;
    }
    match command {
        C::AppSearchMail | C::MailboxClearSearch => search::run(ui, command, tx),
        C::AppToggleSidebar | C::AppAddAccount => shell::run(ui, command, tx),
        C::AppOpenSettings | C::AppOpenShortcuts | C::SettingsFocusSearch => {
            settings::run(ui, command, tx);
        }
        C::AppUndo => undo::take(ui, win, None, tx),
        C::ThreadNextConversation | C::ThreadPreviousConversation => {
            mailbox::run(ui, command, tx);
        }
        _ => match command.scope() {
            Scope::Always | Scope::App | Scope::Layer(Layer::Blocking) => {
                nav::run(ui, command, tx);
            }
            Scope::Layer(Layer::Settings) => settings::run(ui, command, tx),
            Scope::Layer(Layer::Search) => search::run(ui, command, tx),
            Scope::Layer(Layer::Composer) => compose::run(ui, command, tx),
            Scope::Layer(Layer::ThreadComposer) => reply::run(ui, win, command, tx),
            Scope::Layer(Layer::Thread) => reader::run(ui, win, command, tx),
            Scope::Layer(Layer::Mailbox) => mailbox::run(ui, command, tx),
            Scope::Layer(Layer::Scheduled) => scheduled::run(ui, command, tx),
            Scope::Layer(Layer::Templates) => templates::run(ui, command, tx),
        },
    }
}

/// Everything but the main window's own pages.
fn works_in_any_window(command: Command) -> bool {
    match command.scope() {
        Scope::Layer(Layer::Thread) => !matches!(
            command,
            Command::ThreadNextConversation | Command::ThreadPreviousConversation
        ),
        Scope::Layer(Layer::ThreadComposer) => true,
        _ => command == Command::AppUndo,
    }
}

// ---------------------------------------------------------------- Keys

/// Makes an element hear shortcuts for as long as it is mounted: the page of a window, and the panel
/// of a dialog that has commands, as Settings does. Popups and other dialogs need nothing.
pub fn listen(el: El, win: WindowId) -> El {
    el.on_key_preview(move |ui: &mut Ui, event, tx| {
        // Before the field, which would act on Mod+Enter itself.
        tx.text_focused() && event.key != Key::Escape && press(ui, win, event, true, tx)
    })
    .key_layer(move |ui: &mut Ui, event, tx| {
        if tx.focused().is_none() {
            // Rune asks this first when the focus is nowhere, before the native menu's own keys have
            // had their turn, so only take note.
            ui.window_mut(win).hotkeys.page_heard = true;
            return false;
        }
        let in_text = tx.text_focused();
        press(ui, win, event, in_text, tx)
    })
}

/// The last to hear a key. With the focus nowhere it is the page's turn.
pub(crate) fn on_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let win = ui.windows.of(tx);
    let is_page = std::mem::take(&mut ui.window_mut(win).hotkeys.page_heard);
    // Only the message editor has formatting to leave out, and it has heard this before.
    if *event == plain_paste() {
        tx.request_paste();
        return true;
    }
    is_page && tx.focused().is_none() && press(ui, win, event, false, tx)
}

/// The first to hear a key.
pub(crate) fn on_key_capture(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let win = ui.windows.of(tx);
    ui.window_mut(win).hotkeys.page_heard = false;
    hints::key_pressed(ui, win);
    event.key == Key::Function(6) && ui.window_mut(win).toasts.focus(tx)
}

pub(crate) fn on_mods(ui: &mut Ui, mods: Mods, tx: &mut Tx) {
    let win = ui.windows.of(tx);
    hints::mods_changed(ui, win, mods, tx);
}

/// Answers whether the key is spent.
fn press(ui: &mut Ui, win: WindowId, event: &KeyEvent, in_text: bool, tx: &mut Tx) -> bool {
    let Some(press) = Press::read(event, tx) else {
        return false;
    };
    let platform = ui.keymap.platform();
    let matching = |command: &Command| {
        ui.keymap.keys(*command).into_iter().any(|binding| {
            (!in_text || works_in_text(*command, binding)) && press.matches(binding, platform)
        })
    };
    let mut matches: Vec<Command> = Command::all()
        .filter(|command| is_active(ui, win, *command) && matching(command))
        .collect();
    // Shortcuts that could meet are refused when they are recorded. Should two do so even then, the
    // nearer one wins.
    matches.sort_by_key(|command| command.scope() == Scope::App);

    let may_repeat = |command: &Command| !tx.key_repeat() || command.repeats();
    let found = matches
        .iter()
        .copied()
        .find(|command| may_repeat(command) && enabled(ui, win, *command));
    if let Some(command) = found {
        run(ui, win, command, tx);
        return true;
    }
    // A Send that cannot run yet, or whose key is still held, must not break the line in the message
    // instead.
    in_text && matches.iter().any(|command| is_delivery(*command))
}

fn is_delivery(command: Command) -> bool {
    matches!(
        command,
        Command::ComposerSend | Command::ComposerSchedule | Command::ThreadComposerSend
    )
}

/// Changes the user's shortcuts and remembers them. Settings checks with [`Keymap::problem`] and
/// [`Keymap::conflicts`] first.
pub fn change_keymap(ui: &mut Ui, change: impl FnOnce(&mut Keymap)) {
    change(&mut ui.keymap);
    let stored = ui.keymap.store();
    ui.prefs.set_shortcuts(stored.as_deref());
}

#[cfg(test)]
mod tests;
