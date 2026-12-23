//! Rows that travel to their new place: mail, scheduled mail, accounts.
//!
//! The view places every row itself, at layout (0, 0) and drawn at `top`
//! through `offset`. Rune's `virtual_rows` lands a row's new place at once,
//! and `frame_motion` would also ease the rows' width behind a sidebar toggle.
//!
//! So Rune's layout knows nothing of where a row is: work out scroll targets
//! and the visible window from the same `top`s.
//!
//! A change that did not start from this window's input (a sync, a timer, an
//! undo running out) has to call `tx.animated()`, or Rune lands it at once.
//! A new list (another mailbox or search) must not glide: give the stack
//! another key.

use crate::island::island;
use crate::look::Look;
use crate::motion::secs;
use rune::{El, Transition, el};

/// The rows' container, `height` being that of the whole list. Its key says
/// which list this is: under a new key the first rows are there at once, and
/// only later ones fade in.
pub fn glide_stack(key: impl Into<String>, height: f32) -> El {
    el().key(key.into())
        .w_full()
        .h(height)
        .instant_changes()
        .mount_whole()
}

/// One row of a [`glide_stack`]. The key must hold the account's id: two
/// accounts can have the same thread id.
pub fn glide_row(look: Look, key: impl Into<String>, top: f32, height: f32, content: El) -> El {
    let fade = look.motion.motion_tween(secs::ROW_FADE);
    let shell = el()
        .key(key.into())
        .absolute(0.0, 0.0)
        .w_full()
        .h(height)
        .offset(0.0, top)
        .offset_motion(look.motion.motion_tween(secs::ROW_GLIDE))
        .transition(Transition::opacity())
        .transition_motion(fade, fade);
    island(shell, content.w_full().h_full())
}
