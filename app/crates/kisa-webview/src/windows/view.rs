//! One message as Kisa has it: where it stands, what its page is asked, and what that answers.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use rune::{Color, El, NativeView, Tx, el};
use serde_json::{Value, json};

use super::browser::{self, Browser, Owner};
use super::{deliver, picture, waiting};
use crate::document::{Appearance, Document, ScriptError};
use crate::event::{Event, Failure};
use crate::gate::Gate;
use crate::hosted::{self, Act, Button, Done, Hosted, Input, Pointed};
use crate::snapshot::{self, Area, Snapshot};
use crate::state::{Callback, State};

/// How much of a window is assumed before one is known, in points.
const FIRST_WINDOW: f32 = 1000.0;
/// The highest page in pixels. A graphics card draws nothing over 16,384 in one piece. A longer
/// message is scrolled inside its page, a long way at a time.
const HIGHEST: u32 = 12_000;
/// Answers once the page has drawn itself at this size, which takes it a few frames. A page that
/// does not come to it is shown as it is, rather than not at all.
const DRAWN: &str = "
new Promise((done) => {
  let left = 3;
  const look = () => {
    const isSized =
      Math.abs(innerWidth * devicePixelRatio - WIDTH) < 2 &&
      Math.abs(innerHeight * devicePixelRatio - HEIGHT) < 2;
    left -= isSized ? 1 : 0;
    left > 0 ? requestAnimationFrame(look) : done();
  };
  requestAnimationFrame(look);
  setTimeout(done, 500);
})";
/// The world of Kisa's own scripts, and what they report through.
const WORLD: &str = "kisa";
const REPORT: &str = "kisaReport";
/// How the setup script is used to reporting. A link or an image that is dragged stays where it is.
const BEFORE: &str = "
(() => {
  const report = globalThis.kisaReport;
  const post = (message) => report(JSON.stringify(message));
  Object.defineProperty(window, 'webkit', {
    value: { messageHandlers: { kisa: { postMessage: post } } },
  });
  window.addEventListener('dragstart', (event) => event.preventDefault(), {
    capture: true,
  });

  const { scrollTo } = window;
  let stands = 0;

  globalThis.kisaShow = (top) => {
    scrollTo.call(window, { top, behavior: 'instant' });
    stands = window.scrollY;
    requestAnimationFrame(() =>
      requestAnimationFrame(() => post(['stands', stands]))
    );
  };
  window.addEventListener('scroll', (event) => {
    if (event.target === document && window.scrollY !== stands) {
      stands = window.scrollY;
      post(['strayed']);
    }
  }, { capture: true, passive: true });
})();
";

thread_local! {
    /// The scale of the last window a message was in, without Kisa's own zoom. A message is
    /// measured before it is in one.
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
}

enum Page {
    None,
    Coming,
    Open(Rc<Browser>),
}

#[derive(Clone, Copy, PartialEq)]
struct Shape {
    width: u32,
    height: u32,
    scale: f32,
}

type Picture = Box<dyn FnOnce(Option<Snapshot>)>;

pub(super) struct View {
    this: Weak<View>,
    number: u64,
    state: Rc<State>,
    gate: Gate,
    look: Cell<Appearance>,
    backdrop: Cell<Option<[u8; 3]>>,
    page: RefCell<Page>,
    /// The document in the page, counted, so that answers about the one before are dropped.
    document: Cell<u64>,
    /// Kisa's world in that document, once its scripts run.
    world: Cell<Option<i64>>,
    slot: NativeView,
    /// Which visual of the slot the page is drawn into.
    bound: Cell<u64>,
    /// How much of that visual the page has drawn, in pixels. Whatever else the window once showed
    /// is seen through the rest of the message's place, so that is covered.
    drawn: Cell<[u32; 2]>,
    /// In points.
    width: Cell<f32>,
    height: Cell<f32>,
    /// Where the message begins in its window, once it is in one.
    top: Cell<Option<f32>>,
    window_height: Cell<f32>,
    /// Pixels in a point, with Kisa's zoom.
    scale: Cell<f32>,
    shape: Cell<Option<Shape>>,
    /// Where the page is to stand within the message, in pixels, and where it does.
    wanted: Cell<u32>,
    stands: Cell<u32>,
    calls: RefCell<HashMap<u64, (&'static str, Done)>>,
    pictures: RefCell<HashMap<u64, Picture>>,
    last_call: Cell<u64>,
    input: Input,
}

impl View {
    pub fn new(number: u64, width: f32, callback: Callback) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            number,
            state: State::new(callback),
            gate: Gate::default(),
            look: Cell::new(Appearance::Light),
            backdrop: Cell::new(None),
            page: RefCell::new(Page::None),
            document: Cell::new(0),
            world: Cell::new(None),
            slot: NativeView::new(),
            bound: Cell::new(0),
            drawn: Cell::new([0, 0]),
            width: Cell::new(width.max(1.0)),
            height: Cell::new(crate::MIN_HEIGHT),
            top: Cell::new(None),
            window_height: Cell::new(FIRST_WINDOW),
            scale: Cell::new(SCALE.get()),
            shape: Cell::new(None),
            wanted: Cell::new(0),
            stands: Cell::new(0),
            calls: RefCell::default(),
            pictures: RefCell::default(),
            last_call: Cell::new(0),
            input: Input::default(),
        })
    }

    fn browser(&self) -> Option<Rc<Browser>> {
        match &*self.page.borrow() {
            Page::Open(browser) => Some(Rc::clone(browser)),
            Page::None | Page::Coming => None,
        }
    }

    pub fn describe(&self) -> String {
        format!(
            "{}; drawn into {} of {}; {}",
            super::place::describe(),
            self.bound.get(),
            self.slot.dcomp_generation(),
            self.browser()
                .map_or_else(|| "no page".to_owned(), |browser| browser.describe()),
        )
    }

    pub fn load(&self, document: Document) {
        self.state.take(document);
        self.open();
    }

    /// Shows the document, once there is a page for it.
    fn open(&self) {
        match &*self.page.borrow() {
            Page::None => {}
            Page::Coming => return,
            Page::Open(_) => return self.show_document(),
        }

        self.page.replace(Page::Coming);
        let owner: Weak<dyn Owner> = self.this.clone();
        let view = self.this.clone();

        Browser::open(owner, move |browser| {
            if let Some(view) = view.upgrade() {
                view.opened(browser);
            }
        });
    }

    fn opened(&self, browser: Option<Browser>) {
        // It was closed meanwhile, and the page closes with what holds it.
        if !matches!(&*self.page.borrow(), Page::Coming) {
            return;
        }

        let Some(browser) = browser else {
            self.page.replace(Page::None);
            return self.state.emit(Event::Failed(Failure::Unsupported));
        };

        browser.set_look(self.look.get());

        if let Some(color) = self.backdrop.get() {
            browser.set_backdrop(color);
        }

        browser.tell("Runtime.enable", &json!({}));
        self.page.replace(Page::Open(Rc::new(browser)));
        self.shape.set(None);
        self.bound.set(0);
        self.arrange();
        self.tell_focus();
        self.show_document();

        if self.top.get().is_some() {
            waiting::wait();
        }
    }

    fn show_document(&self) {
        let (Some(browser), Some(document)) =
            (self.browser(), self.state.document.borrow().clone())
        else {
            return;
        };

        self.leave_document();
        let address = self.gate.expect(document.html.to_string(), document.images);

        if !browser.go(&address) {
            self.state.emit(Event::Failed(Failure::Crashed));
        }
    }

    /// Nothing the page still says is about what is shown next.
    fn leave_document(&self) {
        self.document.set(self.document.get() + 1);
        self.world.set(None);
        self.stands.set(0);
        self.state.begin_document();
        self.fail_calls();
    }

    fn fail_calls(&self) {
        let calls = std::mem::take(&mut *self.calls.borrow_mut());
        let pictures = std::mem::take(&mut *self.pictures.borrow_mut());

        for (_, done) in calls.into_values() {
            done(Err(ScriptError::Unavailable), &mut Tx::default());
        }

        for done in pictures.into_values() {
            done(None);
        }
    }

    pub fn close(&self) {
        self.page.replace(Page::None);
        self.fail_calls();
        self.state.close();
    }

    /// Runs `act` with the result, if the page still has the same document then.
    fn ask_page(
        &self,
        method: &str,
        parameters: &Value,
        act: impl FnOnce(&Self, Option<Value>) + 'static,
    ) {
        let Some(browser) = self.browser() else {
            return;
        };
        let view = self.this.clone();
        let document = self.document.get();

        browser.ask(method, parameters, move |result| {
            if let Some(view) = view.upgrade()
                && view.document.get() == document
            {
                act(&view, result);
            }
        });
    }

    /// Kisa's scripts need a world in the new document, which only its frame can be asked for.
    fn make_world(&self) {
        // Only the world of this name gets it.
        self.ask_page(
            "Runtime.addBinding",
            &json!({ "name": REPORT, "executionContextName": WORLD }),
            |_, _| {},
        );
        self.ask_page("Page.getFrameTree", &json!({}), |view, tree| {
            let frame = tree.map(|tree| tree["frameTree"]["frame"]["id"].clone());
            let Some(frame @ Value::String(_)) = frame else {
                return view.failed();
            };

            view.ask_page(
                "Page.createIsolatedWorld",
                &json!({ "frameId": frame, "worldName": WORLD }),
                |view, made| match made.and_then(|made| made["executionContextId"].as_i64()) {
                    Some(world) => view.run_scripts(world),
                    None => view.failed(),
                },
            );
        });
    }

    fn run_scripts(&self, world: i64) {
        let scripts = self
            .state
            .document
            .borrow()
            .as_ref()
            .map(|document| hosted::scripts(&document.scripts));
        let Some(scripts) = scripts else {
            return;
        };

        self.world.set(Some(world));
        self.state.showing.set(true);
        self.evaluate(&format!("{BEFORE}{scripts}\nundefined;"), |view, result| {
            if result.is_none_or(|result| !result["exceptionDetails"].is_null()) {
                view.failed();
            }
        });

        if self.wanted.get() != 0 {
            self.stand();
        }

        self.await_drawing();
    }

    /// Uncovers the page once it has drawn itself.
    fn await_drawing(&self) {
        let bound = self.bound.get();
        let Some(shape) = self.shape.get().filter(|_| bound != 0) else {
            return;
        };

        if self.drawn.get() == [shape.width, shape.height] {
            return;
        }

        let script = DRAWN
            .replace("WIDTH", &shape.width.to_string())
            .replace("HEIGHT", &shape.height.to_string());

        self.evaluate(&script, move |view, _| {
            // Another size or another visual asks for itself.
            if view.shape.get() == Some(shape) && view.bound.get() == bound {
                view.drawn.set([shape.width, shape.height]);
                view.check_drawn();
                deliver(view.number, |_, _| {});
            }
        });
    }

    /// Says so once the page has drawn the message at its height.
    fn check_drawn(&self) {
        let Some(wanted) = self.state.awaits_drawing() else {
            return;
        };
        let is_placed = (self.height.get() - wanted).abs() < 1.0;
        let is_whole = self
            .shape
            .get()
            .is_some_and(|shape| self.drawn.get() == [shape.width, shape.height]);

        if is_placed && is_whole && self.bound.get() == self.slot.dcomp_generation() {
            self.state.drawn();
        }
    }

    fn evaluate(&self, script: &str, act: impl FnOnce(&Self, Option<Value>) + 'static) {
        let Some(world) = self.world.get() else {
            return;
        };

        self.ask_page(
            "Runtime.evaluate",
            &json!({
                "expression": script,
                "contextId": world,
                "awaitPromise": true,
                "returnByValue": true,
                "silent": true,
            }),
            act,
        );
    }

    fn stand(&self) {
        let top = f64::from(self.wanted.get()) / f64::from(self.scale.get());
        self.call(&format!("globalThis.kisaShow?.({top})"));
    }

    pub fn answered(&self, call: u64, value: Option<&str>, tx: &mut Tx) {
        let waiting = self.calls.borrow_mut().remove(&call);

        if let Some((name, done)) = waiting {
            done(hosted::answered(name, value), tx);
        }
    }

    pub fn set_look(&self, look: Appearance) {
        if self.look.replace(look) != look
            && let Some(browser) = self.browser()
        {
            browser.set_look(look);
        }
    }

    pub fn set_backdrop(&self, color: [u8; 3]) {
        if self.backdrop.replace(Some(color)) != Some(color)
            && let Some(browser) = self.browser()
        {
            browser.set_backdrop(color);
        }
    }

    pub fn set_zoom(&self, zoom: f32) {
        let before = self.state.zoom.replace(zoom);

        // A message on screen is told its scale with its place.
        if before != zoom && self.top.get().is_none() {
            self.scale.set(SCALE.get() * zoom);
            self.arrange();
        }
    }

    /// Gives the page its size, and moves it along in a message too long for one.
    fn arrange(&self) {
        let Some(browser) = self.browser() else {
            return;
        };
        let scale = self.scale.get();
        let message = self.message_pixels();
        let window = (self.window_height.get() * scale).ceil() as u32;
        let shape = Shape {
            width: (self.width.get() * scale).round().max(1.0) as u32,
            height: message.min(HIGHEST.max(window * 2)),
            scale,
        };

        if self.shape.replace(Some(shape)) != Some(shape) {
            browser.set_size(shape.width, shape.height, scale);
            let [width, height] = self.drawn.get();
            self.drawn
                .set([width.min(shape.width), height.min(shape.height)]);
            self.await_drawing();
        }

        let seen_from = (-self.top.get().unwrap_or(0.0) * scale).max(0.0) as u32;
        let near = window / 4;
        let from = seen_from.saturating_sub(near);
        let to = (seen_from + window + near).min(message);
        let before = self.wanted.get();
        let is_covered =
            before <= from && before + shape.height >= to && before + shape.height <= message;

        if !is_covered {
            let middle = (seen_from + window / 2).saturating_sub(shape.height / 2);
            self.wanted.set(middle.min(message - shape.height));

            if self.wanted.get() != before {
                self.stand();
            }
        }
    }

    fn message_pixels(&self) -> u32 {
        (self.height.get() * self.scale.get()).ceil().max(1.0) as u32
    }

    pub fn element(&self, host: El) -> El {
        self.window_height
            .set(rune::memo::window_height().unwrap_or(FIRST_WINDOW));
        let scale = self.scale.get();
        let message = self.message_pixels();
        let height = self.shape.get().map_or(message, |shape| shape.height);
        let page = el()
            .absolute(0.0, self.stands.get() as f32 / scale)
            .w_full()
            .h(height as f32 / scale)
            .native_view_under(&self.slot);

        if self.bound.get() != self.slot.dcomp_generation() {
            waiting::wait();
        }

        // Rune makes a window see-through once it has recorded a page, but while the window is
        // solid it leaves out the pages in a scrolling area. This empty box, as large as the
        // message, has it draw the area without the shortcut that does so.
        let recorded = el()
            .absolute(0.0, 0.0)
            .w_full()
            .h(message as f32 / scale)
            .paint_contained_self();

        let host = host.clip_x().clip_y().child(page).child(recorded);

        hosted::listening(self, host.children(self.covers()))
    }

    /// The colour behind the message, over what the page has not drawn yet.
    fn covers(&self) -> Vec<El> {
        let Some([red, green, blue]) = self.backdrop.get() else {
            return Vec::new();
        };
        let scale = self.scale.get();
        let is_bound = self.bound.get() == self.slot.dcomp_generation();
        let [width, height] = if is_bound { self.drawn.get() } else { [0, 0] };
        let (wide, message) = (self.width.get(), self.message_pixels());
        let bottom = self.stands.get() + height;
        let cover = |left: f32, top: f32| {
            el().absolute(left, top)
                .size(wide - left, message as f32 / scale - top)
                .fill(Color::srgb_u8(red, green, blue))
        };
        let mut covers = Vec::new();

        // A pixel lost to rounding is no reason to draw over the edge of a message.
        if bottom + 1 < message {
            covers.push(cover(0.0, bottom as f32 / scale));
        }

        if width as f32 + 1.0 < wide * scale {
            covers.push(cover(width as f32 / scale, 0.0));
        }

        covers
    }

    /// Draws the page into the visual Rune has for it now. False while there is none.
    pub fn bind(&self) -> bool {
        let generation = self.slot.dcomp_generation();
        let (Some(browser), Some(visual), Some(device)) = (
            self.browser(),
            self.slot.dcomp_visual(),
            self.slot.dcomp_device(),
        ) else {
            return self.top.get().is_none();
        };

        if self.bound.get() == generation {
            return true;
        }

        let window = (self.window_height.get() * self.scale.get()).round() as i32;

        if browser.show_in(visual, device, window) {
            self.bound.set(generation);
            self.drawn.set([0, 0]);
            self.await_drawing();
            true
        } else {
            false
        }
    }

    pub fn snapshot(&self, area: Area, done: impl FnOnce(Option<Snapshot>) + 'static) {
        let scale = self.scale.get();
        let region = snapshot::region(
            area,
            [self.width.get(), self.height.get()],
            (self.top.get().unwrap_or(0.0), self.window_height.get()),
            scale,
        );
        let (Some(browser), Some(region)) = (self.browser(), region) else {
            return done(None);
        };
        let call = self.next_call();
        self.pictures.borrow_mut().insert(call, Box::new(done));
        let (view, stands) = (self.number, self.stands.get());

        browser.picture(move |png| {
            // Taking it apart is no work for the thread that draws.
            std::thread::spawn(move || {
                let rgba = png.and_then(|png| picture::cut(&png, region, stands));
                deliver(view, move |view, tx| {
                    tx.live_only();
                    let waiting = view.pictures.borrow_mut().remove(&call);

                    if let Some(done) = waiting {
                        done(rgba.map(|rgba| Snapshot::of(region, scale, rgba)));
                    }
                });
            });
        });
    }

    fn next_call(&self) -> u64 {
        let call = self.last_call.get() + 1;
        self.last_call.set(call);
        call
    }
}

impl Owner for View {
    fn gate(&self) -> &Gate {
        &self.gate
    }

    fn arrived(&self) {
        self.make_world();
    }

    fn failed(&self) {
        self.state.emit(Event::Failed(Failure::Crashed));
    }

    fn said(&self, world: i64, message: String) {
        if self.world.get() != Some(world) {
            return;
        }

        let own = serde_json::from_str::<Value>(&message).unwrap_or_default();

        let looks_different = match own[0].as_str() {
            Some("stands") => {
                let stands = own[1].as_f64().unwrap_or(0.0) * f64::from(self.scale.get());
                let stands = stands.round().max(0.0) as u32;
                self.stands.replace(stands) != stands
            }
            Some("strayed") => {
                self.stand();
                false
            }
            _ => hosted::hear(self, &message),
        };
        self.check_drawn();

        if looks_different {
            // The view is run again unless it is told otherwise.
            deliver(self.number, |_, _| {});
        }
    }

    fn ended(&self, all: bool) {
        // WebView2 is still telling of it, and a page is not to be closed from there.
        deliver(self.number, move |view, _| {
            view.leave_document();

            if all {
                browser::forget_environment();
                view.page.replace(Page::None);
            }

            if view.state.crashed() {
                view.open();
            } else {
                view.state.emit(Event::Failed(Failure::Crashed));
            }
        });
    }
}

impl Hosted for View {
    fn this(&self) -> Weak<Self> {
        self.this.clone()
    }

    fn state(&self) -> &State {
        &self.state
    }

    fn input(&self) -> &Input {
        &self.input
    }

    fn placed(&self, [_, top, width, height]: [f32; 4], tx: &mut Tx) {
        let scale = tx.scale();
        SCALE.set(scale / self.state.zoom.get());
        self.scale.set(scale);
        self.top.set(Some(top));
        self.width.set(width.max(1.0));
        self.height.set(height);

        if self
            .browser()
            .is_some_and(|browser| browser.has_lost_window())
        {
            self.leave_document();
            self.page.replace(Page::None);
            self.open();
        }

        let before = self.shape.get();
        self.arrange();

        if self.bound.get() != self.slot.dcomp_generation() || self.bound.get() == 0 {
            waiting::wait();
        }

        if self.shape.get() == before {
            tx.live_only();
        }
    }

    fn point(&self, pointed: Pointed) {
        let Some(browser) = self.browser() else {
            return;
        };
        let (kind, button) = match (pointed.act, pointed.button) {
            // Chromium selects text only while a move names the button that is held.
            (Act::Move, Button::Left) => ("mouseMoved", "left"),
            (Act::Move | Act::Leave, _) => ("mouseMoved", "none"),
            (Act::Press, Button::Middle) => ("mousePressed", "middle"),
            (Act::Press, _) => ("mousePressed", "left"),
            (Act::Release, Button::Middle) => ("mouseReleased", "middle"),
            (Act::Release, _) => ("mouseReleased", "left"),
        };
        let held = match (pointed.act, pointed.button) {
            (Act::Move | Act::Press, Button::Left) => 1,
            (Act::Press, Button::Middle) => 4,
            _ => 0,
        };
        let (x, y) = if pointed.act == Act::Leave {
            (-1.0, -1.0)
        } else {
            let stands = self.stands.get() as f32 / self.scale.get();
            (pointed.at.0, pointed.at.1 - stands)
        };

        browser.tell(
            "Input.dispatchMouseEvent",
            &json!({
                "type": kind,
                "x": x,
                "y": y,
                "button": button,
                "buttons": held,
                "clickCount": pointed.clicks,
                "modifiers": if pointed.shift { 8 } else { 0 },
            }),
        );
    }

    fn tell_focus(&self) {
        if let Some(browser) = self.browser() {
            browser.tell(
                "Emulation.setFocusEmulationEnabled",
                &json!({ "enabled": self.input.has_focus() }),
            );
        }
    }

    fn call(&self, line: &str) {
        self.evaluate(line, |_, _| {});
    }

    fn ask(&self, name: &'static str, body: String, done: Done) {
        if self.world.get().is_none() || self.browser().is_none() {
            return done(Err(ScriptError::Unavailable), &mut Tx::default());
        }

        let call = self.next_call();
        self.calls.borrow_mut().insert(call, (name, done));
        let number = self.number;

        self.evaluate(
            &format!("(async () => {{\n{body}\n}})()"),
            move |_, result| {
                let value = result
                    .filter(|result| result["exceptionDetails"].is_null())
                    .and_then(|result| Some(result["result"]["value"].as_str()?.to_owned()));

                deliver(number, move |view, tx| {
                    tx.live_only();
                    view.answered(call, value.as_deref(), tx);
                });
            },
        );
    }
}
