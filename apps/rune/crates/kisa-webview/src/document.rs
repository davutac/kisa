//! What a message view is given: a document, what it may load, and the scripts Kisa runs in it.

use std::fmt;
use std::sync::Arc;

/// What a document may fetch. The rule list behind this is the barrier; a policy in the document
/// is a second one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Images {
    /// Nothing leaves the machine. Only `data:` images and fonts are drawn.
    #[default]
    Blocked,
    /// The reader asked for this message's images: `https:` images load, and nothing else.
    AllowedOverHttps,
}

/// A script of Kisa's own. It runs in a content world the page cannot see, and also while the
/// page's own scripts are off.
///
/// `body` is the body of a function: `return` gives the result. Only strings, numbers, booleans
/// and null come back; return `JSON.stringify(..)` for anything larger.
#[derive(Clone, PartialEq, Eq)]
pub struct Script {
    pub(crate) name: &'static str,
    pub(crate) body: Arc<str>,
    pub(crate) again_after_load: bool,
}

impl Script {
    /// `name` appears in events and errors, so it must not hold anything private.
    pub fn new(name: &'static str, body: impl Into<Arc<str>>) -> Self {
        Self {
            name,
            body: body.into(),
            again_after_load: false,
        }
    }

    /// As a document script, run once more when the images have arrived. The first run comes as
    /// soon as the message is parsed, because one slow image can hold back loading for ever.
    pub fn again_after_load(mut self) -> Self {
        self.again_after_load = true;
        self
    }

    pub fn name(&self) -> &'static str {
        self.name
    }
}

impl fmt::Debug for Script {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Script")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// A finished HTML document, as `kisa-html` writes it, and how to show it.
#[derive(Clone, PartialEq, Eq)]
pub struct Document {
    pub(crate) html: Arc<str>,
    pub(crate) images: Images,
    pub(crate) scripts: Vec<Script>,
}

impl Document {
    pub fn new(html: impl Into<Arc<str>>, images: Images) -> Self {
        Self {
            html: html.into(),
            images,
            scripts: Vec::new(),
        }
    }

    /// Adds a script to run when the document is parsed, in the order added. Its result arrives as
    /// [`Event::ScriptFinished`](crate::Event::ScriptFinished).
    pub fn script(mut self, script: Script) -> Self {
        self.scripts.push(script);
        self
    }
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("bytes", &self.html.len())
            .field("images", &self.images)
            .field("scripts", &self.scripts)
            .finish()
    }
}

/// A value passed into or returned from a script. Text may quote the message, so it is not shown
/// in debug output.
#[derive(Clone, PartialEq)]
pub enum ScriptValue {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
}

impl ScriptValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
}

impl fmt::Debug for ScriptValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("Null"),
            Self::Bool(value) => write!(f, "Bool({value})"),
            Self::Number(value) => write!(f, "Number({value})"),
            Self::Text(value) => write!(f, "Text({} bytes)", value.len()),
        }
    }
}

/// Why a script gave no result. The exception itself is withheld, as it may quote the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptError {
    /// The script threw, returned something other than a plain value, or lost its document.
    Failed(&'static str),
    /// There is no page: a headless run, another platform, or a view already closed.
    Unavailable,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(name) => write!(f, "the script {name} did not finish"),
            Self::Unavailable => f.write_str("there is no page to run a script in"),
        }
    }
}

impl std::error::Error for ScriptError {}

/// The look the page follows for `prefers-color-scheme`, form controls and scroll bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Light,
    Dark,
}
