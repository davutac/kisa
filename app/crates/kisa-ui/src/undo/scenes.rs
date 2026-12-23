//! This module's scenes; see `crate::scenes`.

use crate::mailbox::actions::{Action, act};
use crate::scenes::{Scene, find_thread};
use crate::windows::MAIN;

pub(crate) const SCENES: &[Scene] = &[Scene::new("toast-undo", |ui, tx| {
    let key = find_thread(ui, "");
    act(ui, MAIN, Action::Archive, key, tx);
})];
