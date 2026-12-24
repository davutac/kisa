//! How a service answers.

use std::borrow::Cow;
use std::fmt;

/// Text already safe to show. Never holds a password, token, message body or server reply.
///
/// A typed failure that carries words for the user becomes those words; anything else becomes the
/// method's string in [`fallback`](crate::fallback).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserError(Cow<'static, str>);

impl UserError {
    pub fn new(message: impl Into<Cow<'static, str>>) -> Self {
        Self(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

impl From<&'static str> for UserError {
    fn from(message: &'static str) -> Self {
        Self(Cow::Borrowed(message))
    }
}

impl fmt::Display for UserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UserError {}

pub type Reply<T> = Result<T, UserError>;

/// Called exactly once, on any thread. The UI's callback hands the reply to its own thread and
/// checks there that it still wants it, since the user may have moved on.
pub type Done<T> = Box<dyn FnOnce(Reply<T>) + Send + 'static>;

/// [`Done`] for the few methods that cannot fail.
pub type DoneBare<T> = Box<dyn FnOnce(T) + Send + 'static>;
