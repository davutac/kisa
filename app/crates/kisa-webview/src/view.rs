//! The view as the rest of Kisa sees it.

use std::fmt;
use std::rc::Rc;

use rune::{El, el};

use crate::document::{Appearance, Document, Script, ScriptError, ScriptValue};
use crate::event::Event;
#[cfg(target_os = "linux")]
use crate::linux::Page;
#[cfg(target_os = "macos")]
use crate::macos::Page;
use crate::snapshot::{Area, Snapshot};
use crate::stand_in;
#[cfg(windows)]
use crate::windows::Page;

/// The least height a message is given, in points.
pub const MIN_HEIGHT: f32 = 96.0;
/// Past any real message. It only stops a document that grows with its own frame.
const MAX_HEIGHT: f64 = 1_000_000.0;

/// The height of a message's frame for content of this height. The extra point keeps a fraction
/// lost to rounding from cutting off the last line.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn frame_height(content: f64) -> f32 {
    (content.ceil() + 1.0).clamp(f64::from(MIN_HEIGHT), MAX_HEIGHT) as f32
}

/// One message in a web view under Rune's canvas. Clones share the view, and it ends with the
/// last one.
///
/// It belongs to the main thread. In a headless run nothing is created and
/// [`element`](Self::element) draws a stand-in.
#[derive(Clone)]
pub struct MessageView {
    inner: Rc<Inner>,
}

struct Inner {
    /// `None` where there is no web view to host.
    page: Option<Page>,
    callback: Rc<dyn Fn(Event)>,
    width: f32,
}

impl MessageView {
    /// `width` is the width the message will get, so that its first height is already right.
    ///
    /// `on_event` is called on the main thread, sometimes while Rune is drawing, so it should only
    /// queue work. It must not hold a clone of this view, which would then never end.
    pub fn new(width: f32, on_event: impl Fn(Event) + 'static) -> Self {
        let callback: Rc<dyn Fn(Event)> = Rc::new(on_event);
        let page = if rune::is_headless() {
            None
        } else {
            Page::new(width, Rc::clone(&callback))
        };

        Self {
            inner: Rc::new(Inner {
                page,
                callback,
                width,
            }),
        }
    }

    /// Whether messages are shown at all here. False in headless runs and on platforms without
    /// support.
    pub fn is_live(&self) -> bool {
        self.inner.page.is_some()
    }

    /// How the page and its place in the window stand, for the live checks to print.
    #[doc(hidden)]
    pub fn describe(&self) -> String {
        #[cfg(windows)]
        if let Some(page) = &self.inner.page {
            return page.describe();
        }

        #[cfg(target_os = "linux")]
        if self.is_live() {
            return crate::linux::describe();
        }

        format!("live: {}", self.is_live())
    }

    /// Shows `document` in place of the one before. Nothing is loaded until the rules that keep it
    /// off the network are installed.
    pub fn load(&self, document: Document) {
        if let Some(page) = &self.inner.page {
            return page.load(document);
        }

        let emit = &self.inner.callback;

        if rune::is_headless() {
            emit(Event::HeightChanged {
                height: stand_in::height(&document.html, self.inner.width),
                width: self.inner.width,
            });
            emit(Event::Ready);
            emit(Event::Drawn);
        } else {
            emit(Event::Failed(crate::Failure::Unsupported));
        }
    }

    /// The message in the Rune tree: as wide as its parent and `height` high, which should be the
    /// height last reported. Show each view in one place only, and call
    /// [`set_zoom`](Self::set_zoom) first where the window may be zoomed.
    ///
    /// Rune draws over it as usual. It is hidden while a parent is rotated, cached or faded as a
    /// group; use a [`Snapshot`] there.
    ///
    /// It is hidden too while a scroller cuts through a rounded clip around it, so no parent in a
    /// scroller may have `clip_rounded` or `clip_corners`: paint the corners over it instead.
    pub fn element(&self, height: f32) -> El {
        self.element_or(height, || stand_in::element(height))
    }

    /// The same, with another stand-in for headless runs, such as a stored picture.
    pub fn element_or(&self, height: f32, stand_in: impl FnOnce() -> El) -> El {
        let host = el().w_full().h(height);

        match &self.inner.page {
            Some(page) => page.element(host),
            None => host.child(stand_in()),
        }
    }

    /// Runs a script now. `arguments` are variables in it, so text never has to be quoted.
    pub fn run(
        &self,
        script: &Script,
        arguments: &[(&str, ScriptValue)],
        done: impl FnOnce(Result<ScriptValue, ScriptError>) + 'static,
    ) {
        match &self.inner.page {
            Some(page) => page.run(script, arguments, done),
            None => done(Err(ScriptError::Unavailable)),
        }
    }

    /// The text the reader sees, without what the sender hid.
    pub fn visible_text(&self, done: impl FnOnce(Result<String, ScriptError>) + 'static) {
        // Read past a message that shadows `document.body` with an element of its own.
        let script = Script::new(
            "visible-text",
            "const read = Object.getOwnPropertyDescriptor(Document.prototype, 'body').get; \
             return read.call(document).innerText;",
        );
        self.run(&script, &[], move |result| {
            done(result.and_then(|value| match value {
                ScriptValue::Text(text) => Ok(text),
                _ => Err(ScriptError::Failed("visible-text")),
            }));
        });
    }

    /// Takes a picture. `None` when there is nothing to picture.
    pub fn snapshot(&self, area: Area, done: impl FnOnce(Option<Snapshot>) + 'static) {
        match &self.inner.page {
            Some(page) => page.snapshot(area, done),
            None => done(None),
        }
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        if let Some(page) = &self.inner.page {
            page.set_appearance(appearance);
        }
    }

    /// What a page without a background of its own lies on, such as a signature. The view shows
    /// through Rune's canvas from below, so what Rune draws under it is not seen: without this it
    /// is the window's own colour.
    pub fn set_backdrop(&self, color: rune::Color) {
        if let Some(page) = &self.inner.page {
            page.set_backdrop(color);
        }
    }

    /// Follows `rune::Cx::zoom`, which every element around the message follows too. 1 is the size
    /// the sender chose. Sizes in this crate are in Rune's points, so they stay as they are, except
    /// that a message that wraps elsewhere now has another height.
    pub fn set_zoom(&self, zoom: f32) {
        if let Some(page) = &self.inner.page
            && zoom.is_finite()
        {
            page.set_zoom(zoom);
        }
    }

    /// Copies the selected text, as the Copy command does.
    pub fn copy(&self) {
        if let Some(page) = &self.inner.page {
            page.copy();
        }
    }

    pub fn select_all(&self) {
        if let Some(page) = &self.inner.page {
            page.select_all();
        }
    }

    pub fn has_focus(&self) -> bool {
        self.inner.page.as_ref().is_some_and(Page::has_focus)
    }

    /// Gives the keyboard back to Rune if the message has it.
    pub fn release_focus(&self) {
        if let Some(page) = &self.inner.page {
            page.release_focus();
        }
    }
}

impl PartialEq for MessageView {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for MessageView {}

impl fmt::Debug for MessageView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageView")
            .field("live", &self.is_live())
            .finish_non_exhaustive()
    }
}
