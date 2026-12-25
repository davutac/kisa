//! The one state all windows share.

use crate::backend::{Backend, Post};
use crate::clock::Clock;
use crate::data::Data;
use crate::host::Host;
use crate::hotkeys::Keymap;
use crate::mailbox::actions::Runs;
use crate::prefs::Prefs;
use crate::undo::held_send::HeldSends;
use crate::windows::{MAIN, WindowId, Windows};
use crate::{events, gate, reply};
use kisa_contracts::KisaService;
use kisa_kit::motion::Motion;
use kisa_kit::ui::toast::{Toast, ToastId, ToastKind};
use rune::{ImageCache, Tx, Waker};
use std::cell::Cell;
use std::sync::Arc;

/// Everything the views read.
///
/// - [`data`](Self::data): what the engine told us, the same for every window
/// - [`windows`](Self::windows), through [`main`](Self::main), [`window`](Self::window) and
///   [`reader`](Self::reader): what belongs to one window
/// - the engine: [`ask`](Self::ask), [`after`](Self::after)
pub struct Ui {
    pub(crate) backend: Backend,
    pub data: Data,
    pub windows: Windows,
    pub clock: Clock,
    pub(crate) host: Box<dyn Host>,
    pub prefs: Prefs,
    /// The shortcuts in use. Change them with [`hotkeys::change_keymap`](crate::hotkeys::change_keymap).
    pub keymap: Keymap,
    /// Decodes and keeps pictures. Every image on screen comes from it.
    pub images: ImageCache,
    /// Asks Rune for a frame, for a picture that has been decoded.
    pub(crate) waker: Waker,
    /// Changes to mail under way. They outlive the window they were made in.
    pub(crate) runs: Runs,
    pub(crate) held_sends: HeldSends,
    pub(crate) expected_drafts: reply::ExpectedDrafts,
    pub(crate) reply_notes: reply::KeptNotes,
    /// As the last view had it. `poll` has no other way to know whether motion is reduced.
    pub(crate) motion: Cell<Option<Motion>>,
    /// As the last view was drawn.
    pub(crate) is_dark: Cell<bool>,
    pub(crate) is_prepared: bool,
}

/// What the app, a scene or a test brings.
pub struct Parts {
    pub service: Arc<dyn KisaService>,
    pub post: Post,
    pub prefs: Prefs,
    pub clock: Clock,
    pub host: Box<dyn Host>,
}

impl Ui {
    /// Subscribes to the engine and starts it. The first answers arrive with the next frame.
    pub fn new(parts: Parts) -> Self {
        let subscription = events::subscribe(&*parts.service, parts.post.clone());
        let keymap = Keymap::read(parts.prefs.shortcuts().as_deref());
        // There is nothing to wake until Rune hands over its waker.
        let waker: Waker = Arc::new(|| {});
        let mut ui = Self {
            backend: Backend::new(parts.service, parts.post, subscription),
            data: Data::default(),
            windows: Windows::default(),
            clock: parts.clock,
            host: parts.host,
            prefs: parts.prefs,
            keymap,
            images: ImageCache::new(waker.clone()),
            waker,
            runs: Runs::default(),
            held_sends: HeldSends::default(),
            expected_drafts: reply::ExpectedDrafts::default(),
            reply_notes: reply::KeptNotes::default(),
            motion: Cell::new(None),
            is_dark: Cell::new(false),
            is_prepared: false,
        };
        gate::start(&mut ui);
        ui
    }

    pub(crate) fn set_waker(&mut self, waker: Waker) {
        self.images = ImageCache::new(waker.clone());
        self.waker = waker;
    }

    /// Shows a toast in a window.
    pub fn toast(&mut self, win: WindowId, toast: Toast<Self>, tx: &mut Tx) -> ToastId {
        self.window_mut(win).toasts.show(tx, toast)
    }

    /// Shows what went wrong as a toast. `message` is the reply's `UserError`, or a text of the
    /// TypeScript app.
    pub fn show_error(&mut self, win: WindowId, message: impl Into<String>, tx: &mut Tx) {
        self.toast(win, Toast::new(ToastKind::Error, message), tx);
    }

    /// Whether something lies over the window's page: a question, a dialog, the search bar or the
    /// closing screen. A message is a native view above everything Rune draws, so while this holds
    /// `reader` shows a picture of it in its place, which the blur can then cover.
    pub fn is_covered(&self, win: WindowId) -> bool {
        let Some(window) = self.window(win) else {
            return false;
        };
        let main = self.main();
        window.confirms.is_open()
            || window.labels.is_open()
            || main.gate.is_closing()
            || (win == MAIN
                && (main.settings.is_open()
                    || main.search.is_open()
                    || main.templates.is_picking()))
    }
}
