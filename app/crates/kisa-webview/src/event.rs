//! What a message view reports.

use std::fmt;

use crate::document::ScriptValue;

/// A web address the reader pressed. It is always `http:` or `https:`. Such addresses often name
/// the reader, so debug output leaves it out.
#[derive(Clone, PartialEq, Eq)]
pub struct Link(String);

impl Link {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn new(url: String) -> Self {
        Self(url)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Link(..)")
    }
}

/// Sent on the main thread, sometimes while Rune is drawing. A handler should only queue work,
/// which is what `AppHandle::update` does.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The message is parsed, its scripts have run and its height is known. Images may still be on
    /// their way.
    Ready,
    /// The message stands in the window as it was reported, at its height: what covered its place
    /// until now can go. Once for every document, after [`Ready`](Self::Ready).
    Drawn,
    /// The height the message needs at this width, in Rune's points under the zoom the view
    /// was given. At least
    /// [`MIN_HEIGHT`](crate::MIN_HEIGHT).
    HeightChanged { height: f32, width: f32 },
    /// A link was pressed. Nothing was opened.
    LinkActivated(Link),
    /// A mouse button went down in the message. Rune does not see that press.
    Pressed,
    /// A key pressed with the message focused went to Rune instead of the page.
    KeyForwarded,
    /// The message took or gave up the keyboard.
    FocusChanged(bool),
    /// Text in the message became selected, or no longer is.
    SelectionChanged(bool),
    /// The selection was copied by keyboard, menu or [`MessageView::copy`](crate::MessageView::copy).
    Copied,
    /// A document script returned. The value is null when it returned nothing.
    ScriptFinished {
        name: &'static str,
        value: ScriptValue,
    },
    /// The message is not, or no longer, shown.
    Failed(Failure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The rules that block remote loads could not be installed, so nothing was loaded.
    RulesUnavailable,
    /// WebKit's process for this message stopped more than once.
    Crashed,
    /// A document script threw.
    Script(&'static str),
    /// The system has no web view, or none that can keep a message in. See
    /// [`WEB_VIEW`](crate::WEB_VIEW).
    Unsupported,
}
