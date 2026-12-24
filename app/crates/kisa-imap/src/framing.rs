//! Cutting what the server sends into whole responses.
//!
//! A response ends at a line break, except that a line ending in `{n}` is followed by `n` bytes
//! of anything (a literal) and then goes on. This only counts bytes; [`crate::wire`] reads them.

use crate::limits;

/// The server sent more than any honest server would. Nothing after it can be trusted to be read
/// at the right place, so the connection ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a response is larger than allowed")]
pub(crate) struct TooLarge;

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameLimits {
    pub literal: usize,
    pub response: usize,
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            literal: limits::LITERAL_BYTES,
            response: limits::RESPONSE_BYTES,
        }
    }
}

/// Collects bytes and hands out whole responses, wherever the bytes were split on the way.
/// Holds at most one unfinished response and one read's worth of bytes after it.
#[derive(Default)]
pub(crate) struct FrameDecoder {
    limits: FrameLimits,
    buffer: Vec<u8>,
    /// Where the response being read begins; what is before was handed out.
    start: usize,
    /// Where the current line begins: after the last literal, if there is one.
    line: usize,
    /// How far the search for the line's end got. May point past the buffer, into a literal
    /// still on its way.
    searched: usize,
}

impl FrameDecoder {
    #[cfg(test)]
    pub fn with_limits(limits: FrameLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.line -= self.start;
            self.searched -= self.start;
            self.start = 0;
        }

        self.buffer.extend_from_slice(bytes);
    }

    /// The next response without its line break, or `None` when it needs more bytes. Empty lines
    /// are skipped.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, TooLarge> {
        loop {
            let unsearched = self.buffer.get(self.searched..).unwrap_or_default();

            let Some(found) = unsearched.iter().position(|&byte| byte == b'\n') else {
                // Inside a literal, `searched` is already where it ends.
                self.searched = self.searched.max(self.buffer.len());

                return if self.searched - self.start > self.limits.response {
                    Err(TooLarge)
                } else {
                    Ok(None)
                };
            };

            let end = self.searched + found + 1;

            if let Some(length) = literal_length(&self.buffer[self.line..end]) {
                if length > self.limits.literal {
                    return Err(TooLarge);
                }

                self.line = end + length;
                self.searched = self.line;

                if self.line - self.start > self.limits.response {
                    return Err(TooLarge);
                }
                continue;
            }

            if end - self.start > self.limits.response {
                return Err(TooLarge);
            }

            let frame = self.take(end);

            if !frame.is_empty() {
                return Ok(Some(frame));
            }
        }
    }

    /// What arrived after the last response, for whoever reads the connection next.
    pub fn take_rest(&mut self) -> Vec<u8> {
        let rest = self.buffer.split_off(self.start);
        *self = Self {
            limits: self.limits,
            ..Self::default()
        };

        rest
    }

    /// The response ending at `end`, without its line break and the zero bytes some servers put
    /// before a line.
    fn take(&mut self, end: usize) -> Vec<u8> {
        let line = &self.buffer[self.start..end];
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let padding = line.iter().take_while(|&&byte| byte == 0).count();
        let frame = padding..line.len();

        let taken = if self.start == 0 && end == self.buffer.len() && padding == 0 {
            // The usual case for a large response: nothing is copied.
            let mut whole = std::mem::take(&mut self.buffer);
            whole.truncate(frame.end);
            self.start = 0;
            whole
        } else {
            let taken = line[frame].to_vec();
            self.start = end;
            taken
        };

        self.line = self.start;
        self.searched = self.start;
        taken
    }
}

/// The length of the literal a line announces at its end: `{12}`, or `{12+}` as clients write it.
pub(crate) fn literal_length(line: &[u8]) -> Option<usize> {
    let line = line.strip_suffix(b"\n")?;
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let line = line.strip_suffix(b"}")?;
    let line = line.strip_suffix(b"+").unwrap_or(line);
    let digits = line.iter().rev().take_while(|byte| byte.is_ascii_digit());
    let digits = line.len() - digits.count()..line.len();

    if digits.is_empty() || digits.start == 0 || line[digits.start - 1] != b'{' {
        return None;
    }

    // Too long for a number means too long for a literal.
    let digits = std::str::from_utf8(&line[digits]).ok()?;
    Some(digits.parse().unwrap_or(usize::MAX / 4))
}
