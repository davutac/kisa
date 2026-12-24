//! A sign-in code read from a message.

use std::fmt;

/// Its `Debug` output hides the code, so it cannot reach a log or an error by accident.
#[derive(Clone, Eq, PartialEq)]
pub struct OneTimeCode(String);

impl OneTimeCode {
    pub(crate) fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    /// The code itself, for the clipboard.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for OneTimeCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("OneTimeCode(redacted)")
    }
}
