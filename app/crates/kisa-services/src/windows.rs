//! Which windows there are, as far as the service has heard from them.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kisa_contracts::WindowId;
use kisa_send::drafts::OpenWindows;

#[derive(Default)]
pub struct Windows(Mutex<Known>);

#[derive(Default)]
struct Known {
    open: HashSet<WindowId>,
    /// No id is given twice, so what a closed window asked for last is refused.
    closed: HashSet<WindowId>,
}

impl Windows {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Called with each request of a window. False when it has closed.
    pub fn is_open(&self, window: WindowId) -> bool {
        let mut known = self.known();
        let is_open = !known.closed.contains(&window);

        if is_open {
            known.open.insert(window);
        }

        is_open
    }

    pub fn close(&self, window: WindowId) {
        let mut known = self.known();
        known.open.remove(&window);
        known.closed.insert(window);
    }
}

impl OpenWindows for Windows {
    /// Those that asked for a draft or an attachment. Another has nothing to be told of.
    fn ids(&self) -> Vec<WindowId> {
        self.known().open.iter().copied().collect()
    }
}
