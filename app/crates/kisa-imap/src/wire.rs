//! The values in a response: atoms, strings, literals and lists.
//!
//! Nothing here recurses, and what comes out is never nested deeper than [`limits::DEPTH`], so
//! what reads it may recurse.

use std::borrow::Cow;

use crate::framing::literal_length;
use crate::limits;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    Atom(&'a [u8]),
    /// Escapes are already undone.
    Quoted(Cow<'a, [u8]>),
    Literal(&'a [u8]),
    Nil,
    List(Vec<Token<'a>>),
    /// `BODY[section]<origin>`: which part of a message the next value is.
    Section {
        section: &'a [u8],
        origin: Option<u32>,
    },
}

impl<'a> Token<'a> {
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Atom(bytes) | Self::Literal(bytes) => Some(bytes),
            Self::Quoted(bytes) => Some(bytes),
            Self::Nil | Self::List(_) | Self::Section { .. } => None,
        }
    }

    /// The text of an atom or string. Bytes that are not UTF-8 become replacement characters.
    pub fn text(&self) -> Option<Cow<'_, str>> {
        self.bytes().map(String::from_utf8_lossy)
    }

    pub fn list(&self) -> Option<&[Token<'a>]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn number<N: TryFrom<u64>>(&self) -> Option<N> {
        number(self.bytes()?)
    }

    pub fn is_atom(&self, name: &str) -> bool {
        matches!(self, Self::Atom(atom) if atom.eq_ignore_ascii_case(name.as_bytes()))
    }
}

/// A number written in digits alone.
pub(crate) fn number<N: TryFrom<u64>>(digits: &[u8]) -> Option<N> {
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }

    let value: u64 = std::str::from_utf8(digits).ok()?.parse().ok()?;
    N::try_from(value).ok()
}

/// The response cannot be read as values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a response could not be read")]
pub(crate) struct Unreadable;

/// Reads every value in `input`.
///
/// A list nested deeper than [`limits::DEPTH`] turns the value it is in, one level inside the
/// outermost list, into `NIL`: for a fetched message that is the one item, usually the structure
/// of a message built to be deep, and the rest of the message is still read.
pub(crate) fn tokens(input: &[u8]) -> Result<Vec<Token<'_>>, Unreadable> {
    let mut reader = Reader { input, at: 0 };
    // The lists not yet closed, outermost first; the first is the result.
    let mut open: Vec<Vec<Token<'_>>> = vec![Vec::new()];
    // How many lists are open inside one that is being thrown away.
    let mut discarding = 0_usize;
    let mut count = 0_usize;

    while let Some(byte) = reader.skip_spaces() {
        count += 1;
        if count > limits::TOKENS {
            return Err(Unreadable);
        }

        let token = match byte {
            b'(' => {
                reader.at += 1;

                if discarding > 0 {
                    discarding += 1;
                } else if open.len() > limits::DEPTH {
                    // Two stay open: the result itself and its outermost list.
                    discarding = open.len() - 1;
                    open.truncate(2);
                } else {
                    open.push(Vec::new());
                }
                continue;
            }
            b')' => {
                reader.at += 1;

                if discarding > 1 {
                    discarding -= 1;
                    continue;
                }
                if discarding == 1 {
                    discarding = 0;
                    Token::Nil
                } else {
                    let list = open.pop().ok_or(Unreadable)?;
                    if open.is_empty() {
                        return Err(Unreadable);
                    }
                    Token::List(list)
                }
            }
            b'"' => Token::Quoted(reader.quoted()?),
            b'{' => Token::Literal(reader.literal()?),
            b'~' if reader.input.get(reader.at + 1) == Some(&b'{') => {
                reader.at += 1;
                Token::Literal(reader.literal()?)
            }
            _ => reader.atom()?,
        };

        if discarding == 0 {
            open.last_mut().ok_or(Unreadable)?.push(token);
        }
    }

    match (open.pop(), open.is_empty(), discarding) {
        (Some(result), true, 0) => Ok(result),
        _ => Err(Unreadable),
    }
}

struct Reader<'a> {
    input: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    fn skip_spaces(&mut self) -> Option<u8> {
        while self.peek() == Some(b' ') {
            self.at += 1;
        }
        self.peek()
    }

    fn quoted(&mut self) -> Result<Cow<'a, [u8]>, Unreadable> {
        let start = self.at + 1;
        let mut unescaped: Option<Vec<u8>> = None;
        let mut at = start;

        loop {
            let byte = *self.input.get(at).ok_or(Unreadable)?;
            match byte {
                b'"' => break,
                b'\r' | b'\n' => return Err(Unreadable),
                b'\\' => {
                    let escaped = *self.input.get(at + 1).ok_or(Unreadable)?;
                    unescaped
                        .get_or_insert_with(|| self.input[start..at].to_vec())
                        .push(escaped);
                    at += 2;
                }
                _ => {
                    if let Some(unescaped) = &mut unescaped {
                        unescaped.push(byte);
                    }
                    at += 1;
                }
            }
        }

        self.at = at + 1;
        Ok(unescaped.map_or(Cow::Borrowed(&self.input[start..at]), Cow::Owned))
    }

    fn literal(&mut self) -> Result<&'a [u8], Unreadable> {
        let rest = &self.input[self.at..];
        let line = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or(Unreadable)?
            + 1;
        // `literal_length` looks at the line's end only, and this brace must be the one there.
        if rest[1..line].contains(&b'{') {
            return Err(Unreadable);
        }
        let length = literal_length(&rest[..line]).ok_or(Unreadable)?;
        let literal = rest.get(line..line + length).ok_or(Unreadable)?;

        self.at += line + length;
        Ok(literal)
    }

    /// An atom, `NIL`, or `BODY[…]`. Servers put more into atoms than they may, so only what
    /// must end one does.
    fn atom(&mut self) -> Result<Token<'a>, Unreadable> {
        let start = self.at;

        while let Some(byte) = self.peek() {
            match byte {
                b' ' | b'(' | b')' | b'"' => break,
                b'\r' | b'\n' => return Err(Unreadable),
                b'[' if is_section_name(&self.input[start..self.at]) => return self.section(),
                _ => self.at += 1,
            }
        }

        let atom = &self.input[start..self.at];
        Ok(if atom.eq_ignore_ascii_case(b"NIL") {
            Token::Nil
        } else {
            Token::Atom(atom)
        })
    }

    /// `[HEADER.FIELDS ("X")]<0>`, whose brackets may hold strings and literals of their own.
    fn section(&mut self) -> Result<Token<'a>, Unreadable> {
        self.at += 1;
        let start = self.at;

        loop {
            match self.peek().ok_or(Unreadable)? {
                b']' => break,
                b'"' => {
                    self.quoted()?;
                }
                b'{' => {
                    self.literal()?;
                }
                b'\r' | b'\n' => return Err(Unreadable),
                _ => self.at += 1,
            }
        }

        let section = &self.input[start..self.at];
        self.at += 1;
        let mut origin = None;

        if self.peek() == Some(b'<') {
            let rest = &self.input[self.at + 1..];
            let end = rest
                .iter()
                .position(|&byte| byte == b'>')
                .ok_or(Unreadable)?;
            let digits = rest[..end].split(|&byte| byte == b'.').next();
            origin = Some(digits.and_then(number).ok_or(Unreadable)?);
            self.at += end + 2;
        }

        Ok(Token::Section { section, origin })
    }
}

fn is_section_name(atom: &[u8]) -> bool {
    atom.eq_ignore_ascii_case(b"BODY") || atom.eq_ignore_ascii_case(b"BINARY")
}
