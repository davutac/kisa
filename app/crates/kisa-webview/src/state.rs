//! What Kisa knows of one message view, whatever draws it, and what its scripts report.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kisa_message_view::navigation::{Decision, pressed};

use crate::document::{Document, ScriptValue};
use crate::event::{Event, Failure, Link};
use crate::keys::PageFocus;
use crate::scroll::Reach;

pub(crate) type Callback = Rc<dyn Fn(Event)>;

/// How often a message is loaded again after WebKit's process for it stopped.
const CRASH_RELOADS: u8 = 1;

/// Holds no reference to the view, so the view and its delegate can own it without a cycle.
pub(crate) struct State {
    callback: RefCell<Option<Callback>>,
    pub document: RefCell<Option<Document>>,
    /// Counts calls to `load`, so that one overtaken while the rules compile is dropped.
    pub load: Cell<u64>,
    /// How many of Kisa's loads were handed to WebKit and not asked about yet. It asks about each,
    /// also when the next was handed over before it came to the first, and refusing the last would
    /// leave the view empty.
    pub loads_expected: Cell<u32>,
    /// The current document is the one last asked for. Reports from the one before it may still
    /// arrive after a new load was started, and would give the new message the old height.
    pub showing: Cell<bool>,
    /// How often WebKit's process for this document has stopped.
    pub crashes: Cell<u8>,
    pub zoom: Cell<f32>,
    pub focus: Cell<PageFocus>,
    pub has_selection: Cell<bool>,
    pub reach: Cell<Reach>,
    /// The height last reported, as Kisa was told it.
    height: Cell<f32>,
    is_ready: Cell<bool>,
    is_drawn: Cell<bool>,
}

impl State {
    pub fn new(callback: Callback) -> Rc<Self> {
        Rc::new(Self {
            callback: RefCell::new(Some(callback)),
            document: RefCell::new(None),
            load: Cell::new(0),
            loads_expected: Cell::new(0),
            showing: Cell::new(false),
            crashes: Cell::new(0),
            zoom: Cell::new(1.0),
            focus: Cell::new(PageFocus::Text),
            has_selection: Cell::new(false),
            reach: Cell::new(Reach::default()),
            height: Cell::new(0.0),
            is_ready: Cell::new(false),
            is_drawn: Cell::new(false),
        })
    }

    /// The callback is released from the cell first: it may well come back into the view.
    pub fn emit(&self, event: Event) {
        let callback = self.callback.borrow().clone();

        if let Some(callback) = callback {
            callback(event);
        }
    }

    /// Takes the next document and counts its load.
    pub fn take(&self, document: Document) -> u64 {
        let load = self.load.get() + 1;
        self.load.set(load);
        self.crashes.set(0);
        self.begin_document();
        self.document.replace(Some(document));
        load
    }

    /// WebKit's process for this message stopped. Whether to load it again: a message that brings
    /// the process down does so every time.
    pub fn crashed(&self) -> bool {
        let crashes = self.crashes.get().saturating_add(1);
        self.crashes.set(crashes);
        // The process that would have asked is gone.
        self.loads_expected.set(0);
        self.begin_document();
        crashes <= CRASH_RELOADS
    }

    pub fn begin_document(&self) {
        self.showing.set(false);
        self.focus.set(PageFocus::Text);
        self.reach.set(Reach::default());
        self.is_ready.set(false);
        self.is_drawn.set(false);

        if self.has_selection.replace(false) {
            self.emit(Event::SelectionChanged(false));
        }
    }

    /// After this nothing is reported, whatever WebKit still delivers.
    pub fn close(&self) {
        self.callback.borrow_mut().take();
        self.document.borrow_mut().take();
        self.load.set(self.load.get() + 1);
        self.showing.set(false);
    }

    /// A report from the page's setup script. The page cannot send one, but the shape is still
    /// checked rather than trusted.
    pub fn receive(&self, message: &[ScriptValue]) {
        if !self.showing.get() {
            return;
        }

        let Some((ScriptValue::Text(kind), rest)) = message.split_first() else {
            return;
        };

        match (kind.as_str(), rest) {
            ("height", [ScriptValue::Number(height), ScriptValue::Number(width)]) => {
                self.report_height(*height, *width);
            }
            (
                "reach",
                [
                    ScriptValue::Bool(left),
                    ScriptValue::Bool(right),
                    ScriptValue::Bool(up),
                    ScriptValue::Bool(down),
                ],
            ) => self.reach.set(Reach {
                left: *left,
                right: *right,
                up: *up,
                down: *down,
            }),
            ("link", [ScriptValue::Text(url)]) => {
                if let Decision::Report(url) = pressed(url) {
                    self.emit(Event::LinkActivated(Link::new(url)));
                }
            }
            ("focus", [ScriptValue::Text(focus)]) => self.focus.set(PageFocus::parse(focus)),
            ("selection", [ScriptValue::Bool(selected)]) => {
                if self.has_selection.replace(*selected) != *selected {
                    self.emit(Event::SelectionChanged(*selected));
                }
            }
            ("script", [ScriptValue::Text(name), value]) => {
                if let Some(name) = self.script_name(name) {
                    self.emit(Event::ScriptFinished {
                        name,
                        value: value.clone(),
                    });
                }
            }
            ("script-failed", [ScriptValue::Text(name)]) => {
                if let Some(name) = self.script_name(name) {
                    self.emit(Event::Failed(Failure::Script(name)));
                }
            }
            ("ready", []) => {
                self.is_ready.set(true);
                self.emit(Event::Ready);
            }
            _ => {}
        }
    }

    fn report_height(&self, height: f64, width: f64) {
        // A view that has not been given a size yet lays the message out in no space at all.
        if !height.is_finite() || !width.is_finite() || width < 1.0 {
            return;
        }

        // Both are in the document's own pixels, which are Rune's points under the same zoom.
        let height = crate::view::frame_height(height);
        self.height.set(height);
        self.emit(Event::HeightChanged {
            height,
            width: width.round() as f32,
        });
    }

    /// How high the message has to stand before it can be called drawn. `None` when it is not ready
    /// for that, or has been already.
    pub fn awaits_drawing(&self) -> Option<f32> {
        (self.is_ready.get() && !self.is_drawn.get()).then(|| self.height.get())
    }

    pub fn drawn(&self) {
        if self.awaits_drawing().is_some() {
            self.is_drawn.set(true);
            self.emit(Event::Drawn);
        }
    }

    fn script_name(&self, name: &str) -> Option<&'static str> {
        let document = self.document.borrow();
        let script = document.as_ref()?.scripts.iter().find(|s| s.name == name)?;

        Some(script.name)
    }
}
