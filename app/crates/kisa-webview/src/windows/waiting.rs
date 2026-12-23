//! Rune makes the visual for a message while it draws, and says nothing about it. So the views that
//! have none yet look again shortly, for as long as there are any.
#![allow(unsafe_code)]

use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

const PAUSE_MS: u32 = 8;
/// About two seconds. A message that is scrolled away has no visual, and asks again when it is
/// next placed.
const TURNS: u32 = 250;

thread_local! {
    static TIMER: Cell<usize> = const { Cell::new(0) };
    static LEFT: Cell<u32> = const { Cell::new(0) };
}

pub(super) fn wait() {
    LEFT.set(TURNS);

    if TIMER.get() == 0 {
        // SAFETY: the timer belongs to this thread, which runs `look` from its messages.
        TIMER.set(unsafe { SetTimer(None, 0, PAUSE_MS, Some(look)) });
    }
}

extern "system" fn look(_: HWND, _: u32, timer: usize, _: u32) {
    let mut is_done = true;

    for view in super::all() {
        is_done &= view.bind();
    }

    let left = LEFT.get().saturating_sub(1);
    LEFT.set(left);

    if is_done || left == 0 {
        // SAFETY: the timer is this thread's own.
        let _ = unsafe { KillTimer(None, timer) };
        TIMER.set(0);
    }
}
