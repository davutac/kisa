//! One message as Kisa has it: the strips it is drawn from, and the input over it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use kisa_message_view::navigation::{Decision, pressed};
use kisa_message_view::protocol::{
    Action, Answer, Order, Pointer, Report, STRIP, Size, Strip, View as Number,
};
use rune::{El, Pixels, Tx, el};

use super::program;
use crate::document::{Appearance, Document, Images, ScriptError};
use crate::event::{Event, Failure, Link};
use crate::hosted::{self, Act, Button, Done, Hosted, Input, Pointed};
use crate::snapshot::{self, Area, Snapshot};
use crate::state::{Callback, State};

/// How much of a window is assumed before one is known, in points.
const FIRST_WINDOW: f32 = 1000.0;

thread_local! {
    /// The scale of the last window a message was in, without Kisa's own zoom. A message is
    /// measured before it is in one.
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
}

/// A strip as it was last sent. The bytes are kept for pictures of the message.
#[derive(Default)]
struct Piece {
    pixels: Pixels,
    drawn: Option<(u32, Arc<[u8]>)>,
}

/// The part of the message that is drawn, in pixels.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Band {
    top: u32,
    height: u32,
}

pub(super) struct View {
    this: Weak<View>,
    state: Rc<State>,
    look: Cell<Appearance>,
    /// `None` until something is loaded: the look is not known before.
    number: Cell<Option<Number>>,
    /// In points.
    width: Cell<f32>,
    height: Cell<f32>,
    /// Where the message begins in its window, once it is in one.
    top: Cell<Option<f32>>,
    window_height: Cell<f32>,
    /// Pixels in a point, with Kisa's zoom.
    scale: Cell<f32>,
    size: Cell<Option<Size>>,
    band: Cell<Band>,
    strips: RefCell<BTreeMap<u32, Piece>>,
    calls: RefCell<HashMap<u64, (&'static str, Done)>>,
    last_call: Cell<u64>,
    input: Input,
}

impl View {
    pub fn new(width: f32, callback: Callback) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            state: State::new(callback),
            look: Cell::new(Appearance::Light),
            number: Cell::new(None),
            width: Cell::new(width.max(1.0)),
            height: Cell::new(crate::MIN_HEIGHT),
            top: Cell::new(None),
            window_height: Cell::new(FIRST_WINDOW),
            scale: Cell::new(SCALE.get()),
            size: Cell::new(None),
            band: Cell::default(),
            strips: RefCell::default(),
            calls: RefCell::default(),
            last_call: Cell::new(0),
            input: Input::default(),
        })
    }

    pub fn look(&self) -> Appearance {
        self.look.get()
    }

    pub fn set_look(&self, look: Appearance) {
        let before = self.look.get();

        if before == look {
            return;
        }

        if self.number.get().is_some() {
            self.leave();
            self.look.set(look);
            self.open();
            self.show_document();
        } else {
            self.look.set(look);
        }
    }

    pub fn load(&self, document: Document) {
        self.state.take(document);

        if self.number.get().is_none() {
            self.open();
        }

        self.show_document();
    }

    /// Opens the message in the program for its look, which is started if need be.
    fn open(&self) {
        let Some(this) = self.this.upgrade() else {
            return;
        };

        if !program::start(self.look.get()) {
            return;
        }

        let number = program::register(&this);
        self.number.set(Some(number));
        self.size.set(None);
        self.arrange();

        if self.input.has_focus() {
            self.tell_focus();
        }
    }

    fn show_document(&self) {
        let Some(view) = self.number.get() else {
            return self.state.emit(Event::Failed(Failure::Unsupported));
        };
        let document = self.state.document.borrow().clone();

        if let Some(document) = document {
            self.send(Order::Load {
                view,
                load: self.state.load.get(),
                html: document.html.to_string(),
                script: hosted::scripts(&document.scripts),
                images: document.images == Images::AllowedOverHttps,
            });
        }
    }

    /// Ends the message's page, but not the message.
    fn leave(&self) {
        if let Some(view) = self.number.take() {
            program::forget(view);
            self.send(Order::Close { view });
        }

        self.fail_calls();
    }

    pub fn close(&self) {
        self.leave();
        self.state.close();
    }

    fn fail_calls(&self) {
        let calls = std::mem::take(&mut *self.calls.borrow_mut());

        if !calls.is_empty() {
            let mut calls: Vec<_> = calls.into_values().collect();
            let mut tx = Tx::default();

            for (_, done) in calls.drain(..) {
                done(Err(ScriptError::Unavailable), &mut tx);
            }
        }
    }

    pub fn rules_failed(&self) {
        self.state.emit(Event::Failed(Failure::RulesUnavailable));
    }

    /// The program is gone, and every page in it.
    pub fn program_ended(&self, was_ready: bool) {
        if let Some(number) = self.number.take() {
            program::forget(number);
        }

        self.fail_calls();

        if !was_ready {
            self.state.emit(Event::Failed(Failure::Unsupported));
        } else if self.state.crashed() {
            self.open();
            self.show_document();
        } else {
            self.state.emit(Event::Failed(Failure::Crashed));
        }
    }

    fn send(&self, order: Order) {
        program::send(self.look.get(), order);
    }

    pub fn receive(&self, answer: Answer, tx: &mut Tx) {
        let mut looks_different = false;

        match answer {
            Answer::Strip(strip) => self.draw(strip),
            Answer::Report(Report::Drawn { view }) => {
                self.send(Order::Next { view });
                self.check_drawn();
            }
            Answer::Report(Report::Shown { load, .. }) => {
                self.state.showing.set(load == self.state.load.get());
            }
            Answer::Report(Report::Said { message, .. }) => {
                looks_different = hosted::hear(self, &message);
                self.check_drawn();
            }
            Answer::Report(Report::Result { call, value, .. }) => {
                let waiting = self.calls.borrow_mut().remove(&call);

                if let Some((name, done)) = waiting {
                    done(hosted::answered(name, value.as_deref()), tx);
                }
            }
            Answer::Report(Report::Pressed { url, .. }) => {
                if let Decision::Report(url) = pressed(&url) {
                    self.state.emit(Event::LinkActivated(Link::new(url)));
                }
            }
            Answer::Report(Report::Stopped { .. }) => {
                self.fail_calls();

                if self.state.crashed() {
                    self.show_document();
                } else {
                    self.state.emit(Event::Failed(Failure::Crashed));
                }
            }
            Answer::Report(Report::Ready { .. } | Report::RulesFailed) => {}
        }

        if !looks_different {
            tx.live_only();
        }
    }

    fn draw(&self, strip: Strip) {
        let mut strips = self.strips.borrow_mut();

        // One that has left the band meanwhile is sent again when it comes back.
        if let Some(piece) = strips.get_mut(&strip.index) {
            let bytes: Arc<[u8]> = strip.pixels.into();
            piece
                .pixels
                .set_shared(strip.width, strip.height, Arc::clone(&bytes));
            piece.drawn = Some((strip.width, bytes));
        }
    }

    /// Says so once every strip of the message at its height has come.
    fn check_drawn(&self) {
        let is_placed = self
            .state
            .awaits_drawing()
            .is_some_and(|wanted| (self.height.get() - wanted).abs() < 1.0);

        let is_whole = {
            let strips = self.strips.borrow();
            !strips.is_empty() && strips.values().all(|piece| piece.drawn.is_some())
        };

        if is_placed && is_whole {
            self.state.drawn();
        }
    }

    /// Decides what is drawn, and tells the program where that changed. Whether other strips are
    /// needed than before.
    fn arrange(&self) -> bool {
        let scale = self.scale.get();
        let width = (self.width.get() * scale).round().max(1.0) as u32;
        let message = whole_strips((self.height.get() * scale).ceil() as u32);
        let window = (self.window_height.get() * scale).ceil() as u32;
        // Half a window more on both sides, so that scrolling meets what is drawn already.
        let height = message.min(whole_strips(window * 2) + STRIP);
        let before = self.band.get();
        let seen_from = (-self.top.get().unwrap_or(0.0) * scale).max(0.0) as u32;
        let near = window / 4;
        let from = seen_from.saturating_sub(near);
        let to = (seen_from + window + near).min(message);
        let is_covered = before.height == height
            && before.top <= from
            && before.top + height >= to
            && before.top + height <= message;
        let top = if is_covered {
            before.top
        } else {
            let middle = (seen_from + window / 2).saturating_sub(height / 2);
            (middle / STRIP * STRIP).min(message - height)
        };
        let band = Band { top, height };
        let size = Size {
            width,
            height,
            scale: f64::from(scale),
        };

        if let Some(view) = self.number.get() {
            let known = self.size.replace(Some(size));

            match known {
                None => self.send(Order::Open { view, size }),
                Some(before) if before != size => self.send(Order::Size { view, size }),
                Some(_) => {}
            }

            if band != before || (known.is_none() && top != 0) {
                self.send(Order::Show { view, top });
            }
        }

        if self.band.replace(band) == band && !self.strips.borrow().is_empty() {
            return false;
        }

        let mut strips = self.strips.borrow_mut();
        let wanted = top / STRIP..(top + height) / STRIP;
        strips.retain(|index, _| wanted.contains(index));

        for index in wanted {
            strips.entry(index).or_default();
        }

        true
    }

    pub fn set_zoom(&self, zoom: f32) {
        let before = self.state.zoom.replace(zoom);

        // A message on screen is told its scale with its place.
        if before != zoom && self.top.get().is_none() {
            self.scale.set(SCALE.get() * zoom);

            if self.number.get().is_some() {
                self.arrange();
            }
        }
    }

    pub fn element(&self, host: El) -> El {
        self.window_height
            .set(rune::memo::window_height().unwrap_or(FIRST_WINDOW));
        let scale = self.scale.get();
        let side = STRIP as f32 / scale;
        let width = (self.width.get() * scale).round() / scale;
        let strips = self.strips.borrow();
        let strips = strips.iter().map(|(index, piece)| {
            el().absolute(0.0, *index as f32 * side)
                .size(width, side)
                .pixels(&piece.pixels)
        });
        let host = host.clip_x().clip_y().children(strips);

        hosted::listening(self, host)
    }

    /// Put together from the strips on hand, which are what is on screen.
    pub fn snapshot(&self, area: Area) -> Option<Snapshot> {
        let [left, top, right, bottom] = snapshot::region(
            area,
            [self.width.get(), self.height.get()],
            (self.top.get().unwrap_or(0.0), self.window_height.get()),
            self.scale.get(),
        )?;
        let row = (right - left) as usize * 4;
        let mut rgba = vec![0; row * (bottom - top) as usize];
        let strips = self.strips.borrow();
        let mut found = false;

        for (y, line) in (top..bottom).zip(rgba.chunks_exact_mut(row)) {
            let Some((width, bytes)) = strips
                .get(&(y / STRIP))
                .and_then(|piece| piece.drawn.as_ref())
            else {
                continue;
            };
            let start = ((y % STRIP) * width + left) as usize * 4;
            let end = start + (right.min(*width).saturating_sub(left)) as usize * 4;

            if let Some(from) = bytes.get(start..end) {
                line[..from.len()].copy_from_slice(from);
                found = true;
            }
        }

        found.then(|| Snapshot::of([left, top, right, bottom], self.scale.get(), rgba))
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

        if !self.arrange() {
            tx.live_only();
        }

        // All of it may have been drawn before it got this place, and the program then has nothing
        // more to report.
        self.check_drawn();
    }

    fn point(&self, pointed: Pointed) {
        let Some(view) = self.number.get() else {
            return;
        };
        let scale = self.scale.get();
        let (x, y) = pointed.at;

        self.send(Order::Pointer {
            view,
            pointer: Pointer {
                action: match pointed.act {
                    Act::Move => Action::Move,
                    Act::Press => Action::Press,
                    Act::Release => Action::Release,
                    Act::Leave => Action::Leave,
                },
                x: f64::from(x * scale),
                y: f64::from(y * scale),
                button: match pointed.button {
                    Button::None => 0,
                    Button::Left => 1,
                    Button::Middle => 2,
                },
                clicks: pointed.clicks,
                shift: pointed.shift,
                held: pointed.act == Act::Move && pointed.button == Button::Left,
            },
        });
    }

    fn tell_focus(&self) {
        if let Some(view) = self.number.get() {
            self.send(Order::Focus {
                view,
                focused: self.input.has_focus(),
            });
        }
    }

    fn call(&self, line: &str) {
        if let Some(view) = self.number.get() {
            self.send(Order::Run {
                view,
                call: 0,
                script: line.to_owned(),
            });
        }
    }

    fn ask(&self, name: &'static str, body: String, done: Done) {
        let Some(view) = self.number.get() else {
            return done(Err(ScriptError::Unavailable), &mut Tx::default());
        };
        let call = self.last_call.get() + 1;
        self.last_call.set(call);
        self.calls.borrow_mut().insert(call, (name, done));
        self.send(Order::Run {
            view,
            call,
            script: body,
        });
    }
}

fn whole_strips(pixels: u32) -> u32 {
    pixels.max(1).next_multiple_of(STRIP)
}
