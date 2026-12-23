//! How shortcuts are shown: in tooltips, beside fields, and on the sidebar's rows while Mod is held.

use super::keys::{self, format};
use super::{Command, Scope, top_layer};
use crate::ui::Ui;
use crate::windows::WindowId;
use rune::{El, HelpKey, Mods, Tx};
use std::time::Duration;

/// Long enough that an ordinary chord never flashes the hints.
const REVEAL_AFTER: Duration = Duration::from_millis(400);

/// How far the hold of Mod has come in one window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Hold {
    #[default]
    None,
    /// Mod is down by itself. The number tells this hold from the ones before it.
    Waiting(u64),
    /// Another key came first: nothing shows until Mod is pressed anew.
    Chord,
    Revealed,
}

/// The command's keys as keycaps, `["R", "⌘R"]`. A place with room for one shows the first.
pub fn hint(ui: &Ui, command: Command) -> Vec<String> {
    let platform = ui.keymap.platform();
    ui.keymap
        .keys(command)
        .into_iter()
        .map(|binding| format(binding, platform))
        .collect()
}

/// The first key with Mod in it, which is what the sidebar shows while Mod is held.
pub fn mod_hint(ui: &Ui, command: Command) -> Option<String> {
    ui.keymap
        .keys(command)
        .into_iter()
        .find(|binding| binding.starts_with("Mod+"))
        .map(|binding| format(binding, ui.keymap.platform()))
}

/// `Reply (R or ⌘R)`, for places without keycaps.
pub fn title(ui: &Ui, command: Command, text: &str) -> String {
    let hints = hint(ui, command);
    if hints.is_empty() {
        return text.to_owned();
    }
    format!("{text} ({})", hints.join(" or "))
}

/// Gives a control its tooltip: `text` and the command's keys. A control that does one of two things,
/// such as Mark as read and Mark as unread, passes the toggle's command as `also`.
pub fn help(ui: &Ui, control: El, text: &str, command: Command, also: Option<Command>) -> El {
    let hints: Vec<HelpKey> = std::iter::once(command)
        .chain(also)
        .flat_map(|command| hint(ui, command))
        .map(HelpKey::text)
        .collect();
    let control = control.help(text);
    if hints.is_empty() {
        control
    } else {
        control.help_keys(hints)
    }
}

/// Whether Mod has been held long enough to ask for hints. Never while something above the page gives
/// the same keys other meanings.
pub fn hints_revealed(ui: &Ui, win: WindowId) -> bool {
    ui.window(win)
        .is_some_and(|window| window.hotkeys.hold == Hold::Revealed)
        && Scope::App.is_active(top_layer(ui, win))
}

pub(super) fn mods_changed(ui: &mut Ui, win: WindowId, mods: Mods, tx: &mut Tx) {
    let is_mac = tx.key_platform().mac();
    let (held, others) = if is_mac {
        (mods.cmd, mods.ctrl || mods.alt || mods.shift)
    } else {
        // Elsewhere Mod is Control, which Rune reports as `cmd` too.
        (mods.ctrl || mods.cmd, mods.alt || mods.shift || mods.logo)
    };
    let state = &mut ui.window_mut(win).hotkeys;
    match (held, others, state.hold) {
        (false, _, _) => state.hold = Hold::None,
        // Once shown they stay for the whole hold, so that Mod+2 and Mod+3 can follow each other.
        (true, _, Hold::Revealed) | (true, false, Hold::Waiting(_)) => {}
        (true, true, _) => state.hold = Hold::Chord,
        (true, false, Hold::None | Hold::Chord) => {
            state.holds += 1;
            let hold = Hold::Waiting(state.holds);
            state.hold = hold;
            ui.after(win, REVEAL_AFTER, move |ui, _| {
                let state = &mut ui.window_mut(win).hotkeys;
                if state.hold == hold {
                    state.hold = Hold::Revealed;
                }
            });
        }
    }
}

/// A key other than a modifier went down.
pub(super) fn key_pressed(ui: &mut Ui, win: WindowId) {
    let hold = &mut ui.window_mut(win).hotkeys.hold;
    if matches!(hold, Hold::Waiting(_)) {
        *hold = Hold::Chord;
    }
}

/// The window lost the keyboard, and with it the news of Mod being released.
pub(crate) fn forget_hold(ui: &mut Ui, win: WindowId) {
    ui.window_mut(win).hotkeys.hold = Hold::None;
}

/// Whether the key press being handled is one of the command's, for an editor that has to know.
pub fn is_pressed(ui: &Ui, command: Command, event: &rune::KeyEvent, tx: &Tx) -> bool {
    let platform = ui.keymap.platform();
    keys::Press::read(event, tx).is_some_and(|press| {
        ui.keymap
            .keys(command)
            .iter()
            .any(|binding| press.matches(binding, platform))
    })
}
