//! The message as it goes over the wire.

/// How much of the message is prepared at a time.
const PIECE: usize = 16 * 1024;

/// Cuts a message into wire-ready pieces: every line end becomes CRLF, a dot that starts a line
/// is doubled, and the last piece ends with the lone dot that ends the message.
///
/// A bare CR or LF counts as a line end too. Left alone, a server that reads one that way could
/// find the end of the message inside it and take the rest for commands (SMTP smuggling).
pub(crate) struct WireMessage<'a> {
    rest: &'a [u8],
    previous: Previous,
    ended: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Previous {
    LineEnd,
    Return,
    Other,
}

impl<'a> WireMessage<'a> {
    pub(crate) fn new(message: &'a [u8]) -> Self {
        Self {
            rest: message,
            previous: Previous::LineEnd,
            ended: false,
        }
    }
}

impl Iterator for WireMessage<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        if self.ended {
            return None;
        }
        let (piece, rest) = self.rest.split_at(self.rest.len().min(PIECE));
        self.rest = rest;

        let mut wire = Vec::with_capacity(piece.len() + piece.len() / 32 + 8);
        for &byte in piece {
            if self.previous == Previous::Return && byte != b'\n' {
                wire.push(b'\n');
                self.previous = Previous::LineEnd;
            }
            match (byte, self.previous) {
                (b'\n', Previous::Return) => {}
                (b'\n', _) => wire.push(b'\r'),
                (b'.', Previous::LineEnd) => wire.push(b'.'),
                _ => {}
            }
            wire.push(byte);
            self.previous = match byte {
                b'\n' => Previous::LineEnd,
                b'\r' => Previous::Return,
                _ => Previous::Other,
            };
        }
        if self.rest.is_empty() {
            wire.extend_from_slice(match self.previous {
                // Also for an empty message, whose lone dot still needs a line of its own: the
                // command before it ended one.
                Previous::LineEnd => b".\r\n",
                Previous::Return => b"\n.\r\n",
                Previous::Other => b"\r\n.\r\n",
            });
            self.ended = true;
        }
        Some(wire)
    }
}

/// The size to announce (RFC 1870): with CRLF line ends, without the doubled dots and the last.
pub(crate) fn announced_size(message: &[u8]) -> usize {
    let mut size = message.len();
    let mut previous = 0;
    for &byte in message {
        if (byte == b'\n') != (previous == b'\r') {
            size += 1;
        }
        previous = byte;
    }
    if previous == b'\r' { size + 1 } else { size }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(message: &[u8]) -> Vec<u8> {
        WireMessage::new(message).flatten().collect()
    }

    #[test]
    fn no_line_of_a_message_can_end_it() {
        for (message, expected) in [
            (&b"a\r\n.\r\nb\r\n"[..], &b"a\r\n..\r\nb\r\n.\r\n"[..]),
            (b"a\n.\nQUIT\n", b"a\r\n..\r\nQUIT\r\n.\r\n"),
            (b"a\r.\rQUIT\r", b"a\r\n..\r\nQUIT\r\n.\r\n"),
            (b"a\r\r\n.\r\n", b"a\r\n\r\n..\r\n.\r\n"),
            (b".", b"..\r\n.\r\n"),
            (b"..a.b", b"...a.b\r\n.\r\n"),
            (b"a", b"a\r\n.\r\n"),
            (b"", b".\r\n"),
        ] {
            let sent = wire(message);
            assert_eq!(sent, expected, "{:?}", String::from_utf8_lossy(message));
        }
    }

    /// A line end or a dot may fall on either side of a cut.
    #[test]
    fn cuts_change_nothing() {
        let pattern = b"\r\n.\n.\r.x\r\n..";
        for offset in 0..pattern.len() {
            let mut message = vec![b'x'; PIECE - offset];
            message.extend_from_slice(pattern);
            let expected = [
                &message[..PIECE - offset],
                b"\r\n..\r\n..\r\n..x\r\n...\r\n.\r\n",
            ];
            assert_eq!(wire(&message), expected.concat(), "{offset}");
        }
    }

    #[test]
    fn announces_the_size_a_server_counts() {
        for (message, size) in [
            (&b"a\r\n.\r\n"[..], 6),
            (b"a\nb\n", 6),
            (b"a\rb", 4),
            (b"a\r\r\n\n", 7),
            (b"a\r", 3),
            (b"", 0),
        ] {
            let name = String::from_utf8_lossy(message);
            assert_eq!(announced_size(message), size, "{name:?}");
        }
    }
}
