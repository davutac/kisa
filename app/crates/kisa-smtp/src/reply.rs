//! Server replies, read from whatever pieces the network delivers.

/// More than any real reply, and little enough that a server that never finishes one costs
/// nothing.
const MAX_REPLY_BYTES: usize = 64 * 1024;

/// A complete reply. It has no `Debug`: a server may repeat an address or a command in it.
pub(crate) struct Reply {
    lines: Vec<String>,
}

/// The server sent more than a reply can hold without finishing it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TooLong;

/// Bytes received and not yet read as replies.
#[derive(Default)]
pub(crate) struct ReplyBuffer {
    /// Starts at the beginning of a line.
    bytes: Vec<u8>,
    /// How much of `bytes` is known to hold no line end.
    searched: usize,
    /// The lines so far of a reply that goes on.
    lines: Vec<String>,
    /// How many bytes the unfinished reply took, blank lines before it included.
    taken: usize,
}

impl Reply {
    /// The three digits a reply starts with; `None` when it does not start with a code SMTP has.
    pub(crate) fn code(&self) -> Option<u16> {
        self.lines.first().and_then(|line| code_of(line))
    }

    /// 2xx: done.
    pub(crate) fn is_positive(&self) -> bool {
        matches!(self.code(), Some(200..300))
    }

    /// 3xx: go on.
    pub(crate) fn is_intermediate(&self) -> bool {
        matches!(self.code(), Some(300..400))
    }

    /// 4xx or 5xx: refused, for now or for good.
    pub(crate) fn is_refusal(&self) -> bool {
        matches!(self.code(), Some(400..))
    }

    /// The text of each line, without the code.
    pub(crate) fn texts(&self) -> impl Iterator<Item = &str> {
        self.lines
            .iter()
            .map(|line| line.get(4..).unwrap_or_default().trim())
    }
}

impl ReplyBuffer {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// The next complete reply. Blank lines between replies are skipped.
    pub(crate) fn next(&mut self) -> Result<Option<Reply>, TooLong> {
        while let Some(end) = self.bytes[self.searched..]
            .iter()
            .position(|byte| *byte == b'\n')
        {
            let line: Vec<u8> = self.bytes.drain(..=self.searched + end).collect();
            self.searched = 0;
            self.taken += line.len();
            if self.taken > MAX_REPLY_BYTES {
                return Err(TooLong);
            }
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if self.lines.is_empty() && line.trim().is_empty() {
                continue;
            }
            self.lines.push(line.to_owned());
            if !goes_on(line) {
                self.taken = 0;
                let lines = std::mem::take(&mut self.lines);
                return Ok(Some(Reply { lines }));
            }
        }
        self.searched = self.bytes.len();
        if self.taken + self.bytes.len() > MAX_REPLY_BYTES {
            return Err(TooLong);
        }
        Ok(None)
    }

    /// The refusal a server had begun when the connection ended: a last line without its end that
    /// already says 4xx or 5xx. Anything less, or an unfinished "250", proves nothing.
    pub(crate) fn unfinished_refusal(&self) -> Option<u16> {
        let line = String::from_utf8_lossy(&self.bytes);
        let line = line.trim();
        line.get(3..4)
            .and_then(|_| code_of(line))
            .filter(|code| *code >= 400)
    }

    /// Whether nothing but blank space is waiting.
    pub(crate) fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.bytes.iter().all(u8::is_ascii_whitespace)
    }
}

fn code_of(line: &str) -> Option<u16> {
    let (digits, rest) = line.split_at_checked(3)?;
    let separated = rest.is_empty() || rest.starts_with([' ', '-']);
    let valid = matches!(digits.as_bytes(), [b'2'..=b'5', b'0'..=b'9', b'0'..=b'9']);
    if separated && valid {
        digits.parse().ok()
    } else {
        None
    }
}

/// Whether more lines of the same reply follow this one ("250-...").
fn goes_on(line: &str) -> bool {
    let after_digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    after_digits.len() < line.len() && after_digits.starts_with('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(pieces: &[&[u8]]) -> Vec<Option<u16>> {
        let mut buffer = ReplyBuffer::default();
        let mut codes = Vec::new();
        for piece in pieces {
            buffer.push(piece);
            while let Ok(Some(reply)) = buffer.next() {
                codes.push(reply.code());
            }
        }
        codes
    }

    #[test]
    fn reads_the_same_replies_however_the_network_splits_them() {
        let whole = b"\r\n250-a\r\n250-b\r\n250 c\r\n\r\n354\r\n550 no\n";
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(codes(&[whole]), [Some(250), Some(354), Some(550)]);
        assert_eq!(codes(&bytes), [Some(250), Some(354), Some(550)]);
    }

    /// A reply Kisa cannot read must never pass for "accepted".
    #[test]
    fn takes_only_real_codes_for_codes() {
        for unreadable in [
            "OK", "2", "25", "2.0.0 OK", "2500 OK", "250OK", "150 x", "999 x",
        ] {
            let line = format!("{unreadable}\r\n");
            assert_eq!(codes(&[line.as_bytes()]), [None], "{unreadable}");
        }
    }

    #[test]
    fn gives_up_on_a_reply_that_never_ends() {
        for endless in [&b"x"[..], b"\r\n", b"250-more\r\n"] {
            let mut buffer = ReplyBuffer::default();
            let mut received = 0;
            while matches!(buffer.next(), Ok(None)) {
                buffer.push(endless);
                received += endless.len();
                assert!(received <= MAX_REPLY_BYTES + endless.len());
            }
        }
    }

    #[test]
    fn believes_only_a_refusal_from_an_unfinished_line() {
        for (rest, code) in [
            ("554 5.7.1 No", Some(554)),
            ("451-", Some(451)),
            ("554", None),
            ("55", None),
            ("250 2.0.0 OK", None),
            ("", None),
        ] {
            let mut buffer = ReplyBuffer::default();
            buffer.push(rest.as_bytes());
            assert_eq!(buffer.unfinished_refusal(), code, "{rest}");
        }
    }
}
