//! Messages on Windows, in WebView2 under Rune's canvas.

mod browser;
mod picture;
mod software;
mod view;
mod waiting;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use rune::{Color, El, Tx};

use crate::document::{Appearance, Document, Script, ScriptError, ScriptValue};
use crate::hosted::{self, Hosted};
use crate::main_thread::on_main;
use crate::snapshot::{Area, Snapshot};
use crate::state::Callback;
use view::View;

thread_local! {
    static VIEWS: RefCell<HashMap<u64, Weak<View>>> = RefCell::default();
    static LAST: Cell<u64> = const { Cell::new(0) };
}

/// WebView2 wants a folder, though nothing about a message is written there.
pub(crate) fn set_rules_directory(directory: std::path::PathBuf) {
    browser::set_folder(directory);
}

pub(crate) fn make_room_for_pages() {
    software::make_room_for_pages();
}

pub(crate) fn start() {
    browser::start();
}

/// Runs `act` for the view of this number, once Rune is ready for it.
fn deliver(number: u64, act: impl FnOnce(&View, &mut Tx) + Send + 'static) {
    on_main(move |tx| {
        let view = VIEWS.with_borrow(|views| views.get(&number)?.upgrade());

        match view {
            Some(view) => act(&view, tx),
            None => tx.live_only(),
        }
    });
}

fn all() -> Vec<Rc<View>> {
    VIEWS.with_borrow(|views| views.values().filter_map(Weak::upgrade).collect())
}

/// Rune's colours are linear; WebView2 is given sRGB.
fn bytes(color: Color) -> [u8; 3] {
    [color.r, color.g, color.b].map(|linear| {
        let encoded = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };

        (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

pub(crate) struct Page {
    view: Rc<View>,
    number: u64,
}

impl Page {
    pub fn new(width: f32, callback: Callback) -> Option<Self> {
        let number = LAST.get() + 1;
        LAST.set(number);
        let view = View::new(number, width, callback);
        VIEWS.with_borrow_mut(|views| views.insert(number, Rc::downgrade(&view)));
        Some(Self { view, number })
    }

    pub fn load(&self, document: Document) {
        self.view.load(document);
    }

    pub fn describe(&self) -> String {
        self.view.describe()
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
        self.view.snapshot(area, done);
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        self.view.set_look(appearance);
    }

    pub fn set_backdrop(&self, color: Color) {
        self.view.set_backdrop(bytes(color));
    }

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
        VIEWS.with_borrow_mut(|views| views.remove(&self.number));
        self.view.close();
    }
}
