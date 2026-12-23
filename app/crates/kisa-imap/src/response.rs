//! What kind of answer a response is. Its values are read by whoever asked for them.

use std::borrow::Cow;

use crate::wire::{Token, Unreadable, number, tokens};

/// As much of a server's text as is looked at.
const TEXT_BYTES: usize = 4096;

/// A `CAPABILITY` list or `PERMANENTFLAGS` longer than this is no real one.
const CODE_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    No,
    Bad,
    Bye,
    PreAuth,
}

impl Status {
    fn read(word: &[u8]) -> Option<Self> {
        [
            ("OK", Self::Ok),
            ("NO", Self::No),
            ("BAD", Self::Bad),
            ("BYE", Self::Bye),
            ("PREAUTH", Self::PreAuth),
        ]
        .into_iter()
        .find(|(name, _)| word.eq_ignore_ascii_case(name.as_bytes()))
        .map(|(_, status)| status)
    }
}

#[derive(Debug)]
pub(crate) enum Response<'a> {
    /// `+`: the server waits for the rest of a command.
    Continue(&'a [u8]),
    /// The end of the command with this tag, or of the running one when the tag is empty.
    Tagged { tag: &'a [u8], reply: Reply<'a> },
    /// `* OK [CODE] text` and its kin.
    Status(Reply<'a>),
    /// `* 5 EXISTS`.
    Exists(u32),
    /// `* 5 EXPUNGE`: one message less, and every later one moves up.
    Expunge,
    /// `* 5 FETCH (…)`, with the values not yet read.
    Fetch(&'a [u8]),
    /// `* NAME …`, with the values not yet read. The name is as the server wrote it.
    Data { name: &'a [u8], values: &'a [u8] },
}

/// A status line. Its text is the server's and may quote anything, so it is only matched
/// against, never shown or logged.
pub(crate) struct Reply<'a> {
    pub status: Status,
    pub code: Option<Code<'a>>,
    pub text: Cow<'a, str>,
}

#[derive(Clone, Copy)]
pub(crate) struct Code<'a> {
    pub name: &'a [u8],
    pub values: &'a [u8],
}

impl std::fmt::Debug for Reply<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Reply")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl<'a> Code<'a> {
    pub fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name.as_bytes())
    }

    pub fn number<N: TryFrom<u64>>(&self) -> Option<N> {
        number(self.values)
    }

    pub fn tokens(&self) -> Result<Vec<Token<'a>>, Unreadable> {
        tokens(self.values)
    }
}

impl<'a> Response<'a> {
    pub fn read(frame: &'a [u8]) -> Result<Self, Unreadable> {
        let (first, rest) = split_word(frame);

        match first {
            b"+" => Ok(Self::Continue(rest)),
            b"*" => Self::read_untagged(rest),
            // Namecheap answers `BAD "Must issue a STARTTLS command first"`, without any tag. One
            // command runs at a time, so this is about that one.
            b"NO" | b"BAD" => {
                let reply = Reply::read(frame).ok_or(Unreadable)?;
                Ok(Self::Tagged { tag: b"", reply })
            }
            _ if is_tag(first) => {
                let reply = Reply::read(rest).ok_or(Unreadable)?;
                Ok(Self::Tagged { tag: first, reply })
            }
            // Some servers leave out the space after the plus.
            _ if first.starts_with(b"+") => Ok(Self::Continue(&frame[1..])),
            _ => Err(Unreadable),
        }
    }

    fn read_untagged(line: &'a [u8]) -> Result<Self, Unreadable> {
        if let Some(reply) = Reply::read(line) {
            return Ok(Self::Status(reply));
        }

        let (name, values) = split_word(line);

        let Some(count) = number::<u32>(name) else {
            return if name.is_empty() {
                Err(Unreadable)
            } else {
                Ok(Self::Data { name, values })
            };
        };

        let (kind, values) = split_word(values);

        if kind.eq_ignore_ascii_case(b"EXISTS") {
            Ok(Self::Exists(count))
        } else if kind.eq_ignore_ascii_case(b"EXPUNGE") {
            Ok(Self::Expunge)
        } else if kind.eq_ignore_ascii_case(b"FETCH") {
            Ok(Self::Fetch(values))
        } else {
            Ok(Self::Data { name: kind, values })
        }
    }
}

impl<'a> Reply<'a> {
    /// `OK [CODE values] text`. `None` when the first word is no status.
    fn read(line: &'a [u8]) -> Option<Self> {
        let (word, rest) = split_word(line);
        let status = Status::read(word)?;
        let (code, text) = match Code::read(rest) {
            Some((code, text)) => (Some(code), text),
            None => (None, rest),
        };
        let text = &text[..text.len().min(TEXT_BYTES)];

        Some(Self {
            status,
            code,
            text: String::from_utf8_lossy(text),
        })
    }
}

impl<'a> Code<'a> {
    fn read(text: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let inside = text.strip_prefix(b"[")?;
        let end = inside
            .iter()
            .take(CODE_BYTES)
            .position(|&byte| byte == b']')?;
        let (name, values) = split_word(&inside[..end]);

        Some((Self { name, values }, &inside[end + 1..]))
    }
}

/// The bytes up to the first space, and what follows it.
fn split_word(line: &[u8]) -> (&[u8], &[u8]) {
    match line.iter().position(|&byte| byte == b' ') {
        Some(end) => {
            let rest = &line[end..];
            let spaces = rest.iter().take_while(|&&byte| byte == b' ').count();

            (&line[..end], &rest[spaces..])
        }
        None => (line, &[]),
    }
}

fn is_tag(word: &[u8]) -> bool {
    !word.is_empty() && word.iter().all(u8::is_ascii_alphanumeric)
}
