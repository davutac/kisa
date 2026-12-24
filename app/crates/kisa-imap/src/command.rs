//! Writing commands.
//!
//! Every value that comes from outside this crate goes through [`Command::string`] or a method
//! that checks it, so nothing a user or a sender wrote can end a command and begin another.

use zeroize::Zeroizing;

/// A value that IMAP has no way to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a value cannot be written in a command")]
pub(crate) struct Unwritable;

/// What Kisa writes itself is wiped from memory after use, since it may hold a password.
pub(crate) enum Part<'a> {
    Text(Zeroizing<Vec<u8>>),
    Literal(Zeroizing<Vec<u8>>),
    Message {
        bytes: &'a [u8],
        /// `~{n}`: the only literal that may hold zero bytes (RFC 3516).
        is_binary: bool,
    },
}

/// A command without its tag. Never printed: it may hold a password or a message.
pub(crate) struct Command<'a> {
    parts: Vec<Part<'a>>,
    /// Whether the next value stands first in a list, where no space goes before it.
    opens_list: bool,
}

impl<'a> Command<'a> {
    pub fn new(name: &'static str) -> Self {
        Self {
            parts: vec![Part::Text(Zeroizing::new(name.as_bytes().to_vec()))],
            opens_list: false,
        }
    }

    pub fn into_parts(self) -> Vec<Part<'a>> {
        self.parts
    }

    fn text(&mut self) -> &mut Vec<u8> {
        if !matches!(self.parts.last(), Some(Part::Text(_))) {
            self.parts.push(Part::Text(Zeroizing::default()));
        }

        match self.parts.last_mut() {
            Some(Part::Text(text)) => text,
            _ => unreachable!("a text part was just added"),
        }
    }

    /// The text to write the next value to.
    fn next_value(&mut self) -> &mut Vec<u8> {
        let is_first = std::mem::take(&mut self.opens_list);
        let text = self.text();
        if !is_first {
            text.push(b' ');
        }
        text
    }

    /// Adds a word Kisa itself made: a keyword, a number, a UID set.
    pub fn word(mut self, word: &str) -> Self {
        debug_assert!(
            word.bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' ')
        );
        self.next_value().extend_from_slice(word.as_bytes());
        self
    }

    /// Adds base64 that holds a password or token.
    pub fn secret(mut self, encoded: &[u8]) -> Self {
        self.next_value().extend_from_slice(encoded);
        self
    }

    /// Adds text of any kind: quoted where that can hold it, as a literal otherwise.
    pub fn string(mut self, value: &str) -> Result<Self, Unwritable> {
        if value.contains('\0') {
            return Err(Unwritable);
        }

        let text = self.next_value();

        if value.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
            text.push(b'"');
            for byte in value.bytes() {
                if matches!(byte, b'"' | b'\\') {
                    text.push(b'\\');
                }
                text.push(byte);
            }
            text.push(b'"');
        } else {
            self.parts
                .push(Part::Literal(Zeroizing::new(value.as_bytes().to_vec())));
        }

        Ok(self)
    }

    /// Adds `(item item …)`, each written by `write`.
    pub fn list<T>(
        mut self,
        items: impl IntoIterator<Item = T>,
        mut write: impl FnMut(Self, T) -> Result<Self, Unwritable>,
    ) -> Result<Self, Unwritable> {
        self.next_value().push(b'(');
        self.opens_list = true;

        for item in items {
            self = write(self, item)?;
        }

        self.opens_list = false;
        self.text().push(b')');
        Ok(self)
    }

    /// Adds a whole message as a literal.
    pub fn message(mut self, message: &'a [u8], is_binary: bool) -> Self {
        self.next_value();
        self.parts.push(Part::Message {
            bytes: message,
            is_binary,
        });
        self
    }
}

/// Whether `text` can stand without quotes.
pub(crate) fn is_atom(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| {
            byte.is_ascii_graphic()
                && !matches!(byte, b'(' | b')' | b'{' | b'%' | b'*' | b'"' | b'\\' | b']')
        })
}

/// A flag as it is sent, or `None` for one that cannot be set: `\Recent`, which is the
/// server's, and what is no flag at all.
pub(crate) fn to_flag(flag: &str) -> Option<String> {
    const SYSTEM: [&str; 5] = ["\\Seen", "\\Answered", "\\Flagged", "\\Deleted", "\\Draft"];

    if !is_atom(flag.strip_prefix('\\').unwrap_or(flag)) || flag.eq_ignore_ascii_case("\\Recent") {
        return None;
    }

    let known = SYSTEM.iter().find(|known| known.eq_ignore_ascii_case(flag));
    Some(known.map_or(flag, |known| *known).to_owned())
}
