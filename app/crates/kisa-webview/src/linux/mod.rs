//! Messages drawn by a program of their own with WebKitGTK, shown as pictures.
//!
//! Rune cannot host GTK's views on Linux. So the program (the binary of `kisa-message-view`) sends
//! what a message looks like, in strips, and is sent the pointer. Kisa keeps the keyboard and the
//! wheel, and asks the page through scripts of its own for what they should do there.

mod program;
mod view;

use std::rc::Rc;

pub(crate) use program::{describe, start};
use rune::{Color, El};
use view::View;

use crate::document::{Appearance, Document, Script, ScriptError, ScriptValue};
use crate::hosted::{self, Hosted};
use crate::snapshot::{Area, Snapshot};
use crate::state::Callback;

/// See [`crate::set_rules_directory`].
pub(crate) fn set_rules_directory(directory: std::path::PathBuf) {
    program::set_rules_directory(directory);
}

pub(crate) struct Page {
    view: Rc<View>,
}

impl Page {
    pub fn new(width: f32, callback: Callback) -> Option<Self> {
        Some(Self {
            view: View::new(width, callback),
        })
    }

    pub fn load(&self, document: Document) {
        self.view.load(document);
    }

    pub fn element(&self, host: El) -> El {
        self.view.element(host)
    }

    pub fn run(
        &self,
        script: &Script,
        arguments: &[(&str, ScriptValue)],
        done: impl FnOnce(Result<ScriptValue, ScriptError>) + 'static,
    ) {
        hosted::run(&*self.view, script, arguments, |result, _| done(result));
    }

    pub fn snapshot(&self, area: Area, done: impl FnOnce(Option<Snapshot>) + 'static) {
        done(self.view.snapshot(area));
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        self.view.set_look(appearance);
    }

    /// Kisa draws what lies behind the message here, and the message over it.
    pub fn set_backdrop(&self, _: Color) {}

    pub fn set_zoom(&self, zoom: f32) {
        self.view.set_zoom(zoom);
    }

    pub fn copy(&self) {
        hosted::copy(&*self.view);
    }

    pub fn select_all(&self) {
        hosted::select_all(&*self.view);
    }

    pub fn has_focus(&self) -> bool {
        self.view.input().has_focus()
    }

    pub fn release_focus(&self) {
        hosted::release_focus(&*self.view);
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.release_focus();
        self.view.close();
    }
}
