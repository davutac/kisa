//! The example's window, and a way to run steps in it from another thread.

use std::sync::mpsc::channel;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use kisa_html::{ColorScheme, MessageColors, MessageDocument};
use kisa_webview::{Document, Event, Images, MessageView, Script, ScriptValue};
use rune::{AppHandle, Color, Cx, El, KeyEvent, ScrollSpec, Tx, col, el, text};

pub const TITLE: &str = "Kisa message checks";
pub const WIDTH: f32 = 700.0;
pub const PADDING: f32 = 20.0;

pub struct State {
    pub view: Option<MessageView>,
    /// A second message that is never put in the window.
    pub early: Option<MessageView>,
    pub height: f32,
    pub popover: bool,
    pub modal: bool,
    pub narrow: bool,
    /// Rune's own zoom.
    pub zoom: f32,
    /// Keys Rune handed to the app.
    pub keys: Vec<String>,
    pub picture: Option<kisa_webview::Snapshot>,
}

pub fn init() -> State {
    State {
        view: Some(message_view()),
        early: None,
        height: 96.0,
        popover: false,
        modal: false,
        narrow: false,
        zoom: 1.0,
        keys: Vec::new(),
        picture: None,
    }
}

pub fn message_view() -> MessageView {
    MessageView::new(WIDTH - 2.0 * PADDING, |event| LOG.push(event))
}

pub fn on_key(state: &mut State, event: &KeyEvent, _: &mut Tx) -> bool {
    state.keys.push(format!("{:?}", event.key));
    true
}

pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    cx.zoom(state.zoom);
    let ink = Color::srgb_u8(20, 20, 22);
    let mut list = col()
        .key("scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .padding(PADDING)
        .gap(12.0)
        .child(text("Conversation header (Rune)").color(ink));

    if let Some(picture) = &state.picture {
        list = list.child(picture.element().key("picture"));
    } else if let Some(view) = &state.view {
        let mut message = view.element(state.height).radius(12.0);

        if state.narrow {
            message = message.w(300.0);
        }

        #[cfg(not(target_os = "macos"))]
        let message = el().w_full().child(message).on_layout_any(|frame, tx| {
            tx.live_only();
            *crate::native::FRAME.lock().expect("a frame") = Some(frame);
        });

        list = list.child(message);
    }

    list = list.child(text("After the message (Rune)").color(ink));

    for index in 0..30 {
        let row = el()
            .key(format!("row-{index}"))
            .h(60.0)
            .w_full()
            .fill(Color::srgb_u8(214, 222, 236))
            .child(text(format!("row {index}")).color(ink));
        list = list.child(row);
    }

    let mut root = col()
        .w_full()
        .h_full()
        .fill(Color::srgb_u8(236, 240, 247))
        .child(list);

    if state.popover {
        root = root.child(
            el().key("popover")
                .absolute(200.0, 70.0)
                .size(240.0, 120.0)
                .radius(12.0)
                .fill(Color::srgb_u8(30, 30, 34))
                .on_press(|_: &mut State, _: &mut Tx| {})
                .padding(16.0)
                .child(text("Rune popover above").color(Color::srgb_u8(255, 255, 255))),
        );
    }

    if state.modal {
        root = root.child(
            el().key("scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(Color::srgb(0x000000).alpha(0.35))
                .modal(true, |state: &mut State| state.modal = false),
        );
    }

    root
}

/// Every event the message reported, in order.
pub struct Log {
    events: Mutex<Vec<Event>>,
    changed: Condvar,
}

pub static LOG: Log = Log {
    events: Mutex::new(Vec::new()),
    changed: Condvar::new(),
};

impl Log {
    fn push(&self, event: Event) {
        self.events.lock().expect("events").push(event);
        self.changed.notify_all();
    }

    pub fn len(&self) -> usize {
        self.events.lock().expect("events").len()
    }

    pub fn since(&self, start: usize) -> Vec<Event> {
        self.events.lock().expect("events")[start..].to_vec()
    }

    /// The first event from `start` on that `pick` accepts, waiting for it if need be.
    pub fn wait<T>(&self, start: usize, pick: impl Fn(&Event) -> Option<T>) -> Option<T> {
        self.wait_for(Duration::from_secs(10), start, pick)
    }

    pub fn wait_for<T>(
        &self,
        patience: Duration,
        start: usize,
        pick: impl Fn(&Event) -> Option<T>,
    ) -> Option<T> {
        let deadline = Instant::now() + patience;
        let mut events = self.events.lock().expect("events");

        loop {
            if let Some(found) = events[start..].iter().find_map(&pick) {
                return Some(found);
            }

            let left = deadline.checked_duration_since(Instant::now())?;
            events = self.changed.wait_timeout(events, left).expect("events").0;
        }
    }
}

/// Runs steps on the main thread and counts results.
pub struct Driver {
    handle: AppHandle<State>,
    pub failed: usize,
    pub passed: usize,
}

impl Driver {
    pub fn new(handle: AppHandle<State>) -> Self {
        Self {
            handle,
            failed: 0,
            passed: 0,
        }
    }

    pub fn check(&mut self, name: &str, passed: bool, found: impl std::fmt::Debug) {
        if passed {
            self.passed += 1;
            println!("PASS  {name}");
        } else {
            self.failed += 1;
            println!("FAIL  {name}: {found:?}");
        }
    }

    pub fn note(&self, text: impl std::fmt::Display) {
        println!("      {text}");
    }

    pub fn main<T: Send + 'static>(
        &self,
        step: impl FnOnce(&mut State, &mut Tx) -> T + Send + 'static,
    ) -> T {
        let (send, receive) = channel();
        self.handle.update(move |state, tx| {
            let _ = send.send(step(state, tx));
        });
        receive
            .recv_timeout(Duration::from_secs(20))
            .expect("the main thread answers")
    }

    /// Polls until `done`, for what no event announces.
    pub fn until(&self, done: impl Fn(&mut State) -> bool + Send + Sync + Clone + 'static) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);

        while Instant::now() < deadline {
            let done = done.clone();

            if self.main(move |state, _| done(state)) {
                return true;
            }

            std::thread::sleep(Duration::from_millis(10));
        }

        false
    }

    /// Loads a document and waits until it is ready, laid out and placed. Gives its height.
    pub fn load(&self, document: Document) -> Option<f32> {
        let start = LOG.len();
        self.main(move |state, _| state.view.as_ref().expect("a view").load(document));
        LOG.wait(start, |event| (*event == Event::Ready).then_some(()))?;
        self.settle(start)
    }

    /// Has the programs that show messages started, which a new machine may take long for, so that
    /// no check has to be done within that time.
    pub fn warm_up(&self) {
        let start = LOG.len();
        let document = message("<p>first</p>", Images::Blocked);
        self.main(move |state, _| state.view.as_ref().expect("a view").load(document));
        LOG.wait_for(Duration::from_secs(120), start, |event| {
            (*event == Event::Ready).then_some(())
        });
    }

    /// Gives the message the last height it reported since `start`.
    pub fn settle(&self, start: usize) -> Option<f32> {
        let height = LOG
            .since(start)
            .iter()
            .rev()
            .find_map(|event| match event {
                Event::HeightChanged { height, .. } => Some(*height),
                _ => None,
            })?;
        self.main(move |state, _| state.height = height);
        self.until(move |_| {
            let frame = crate::native::message_frame(&crate::native::window(TITLE));
            (frame[3] - f64::from(height)).abs() < 1.0
        });

        Some(height)
    }

    pub fn eval(&self, source: &'static str) -> ScriptValue {
        let (send, receive) = channel();
        self.main(move |state, _| {
            state.view.as_ref().expect("a view").run(
                &Script::new("check", source),
                &[],
                move |result| {
                    let _ = send.send(result);
                },
            );
        });

        receive
            .recv_timeout(Duration::from_secs(10))
            .ok()
            .and_then(Result::ok)
            .unwrap_or(ScriptValue::Null)
    }
}

/// A plain message with the policy `kisa-html` gives one, in short.
pub fn message(body: &str, images: Images) -> Document {
    let remote = match images {
        Images::Blocked => "",
        Images::AllowedOverHttps => " https:",
    };

    Document::new(
        format!(
            r#"<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; font-src data:; form-action 'none'; img-src data: cid:{remote}; style-src 'unsafe-inline'; upgrade-insecure-requests">
<meta name="referrer" content="no-referrer"><base target="_blank">
<style>html, body {{ margin: 0; background: transparent }} body {{ font: 14px/1.55 system-ui }}</style></head>
<body>{body}</body></html>"#
        ),
        images,
    )
}

/// What Kisa makes of a message someone sent.
pub fn shown(html: &str, allows_images: bool) -> Document {
    let plan = MessageColors::of(html).plan(ColorScheme::Light, false);
    let message = MessageDocument::message(html, ColorScheme::Light, plan, allows_images);
    let images = if message.allows_remote_images {
        Images::AllowedOverHttps
    } else {
        Images::Blocked
    };

    message
        .scripts
        .into_iter()
        .fold(Document::new(message.html, images), |document, script| {
            document.script(Script::new(script.name, script.body))
        })
}
