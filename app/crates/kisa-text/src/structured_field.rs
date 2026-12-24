//! The part of RFC 9651 structured fields that `OTP-Token` uses: one string item with parameters.
//!
//! Every other kind of value is still checked, because a field that is malformed anywhere is
//! refused whole. Failures carry no detail: it could be the code.

/// Reads `"string";key=value;…` and hands back the string and the parameter called `parameter`.
/// `None` when the field is malformed, its item is not a string, or the parameter is missing or
/// not a string.
pub(crate) fn parse_string_item(input: &str, parameter: &str) -> Option<(String, String)> {
    let mut cursor = Cursor {
        rest: input.as_bytes(),
    };
    cursor.skip_spaces();
    let item = cursor.string()?;
    let mut found = None;

    while cursor.take(b';') {
        cursor.skip_spaces();
        let key = cursor.key()?;
        let value = if cursor.take(b'=') {
            cursor.bare_item()?
        } else {
            BareItem::Other
        };

        // The last of several parameters with one key wins.
        if key == parameter.as_bytes() {
            found = Some(value);
        }
    }

    cursor.skip_spaces();

    match found {
        Some(BareItem::String(value)) if cursor.rest.is_empty() => Some((item, value)),
        _ => None,
    }
}

enum BareItem {
    String(String),
    /// Well formed, and nothing the caller can use.
    Other,
}

struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn next(&mut self) -> Option<u8> {
        let (first, rest) = self.rest.split_first()?;
        self.rest = rest;

        Some(*first)
    }

    fn take(&mut self, expected: u8) -> bool {
        let found = self.rest.first() == Some(&expected);

        if found {
            self.rest = &self.rest[1..];
        }

        found
    }

    fn take_while(&mut self, matches: impl Fn(u8) -> bool) -> &'a [u8] {
        let length = self
            .rest
            .iter()
            .position(|byte| !matches(*byte))
            .unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(length);
        self.rest = rest;

        taken
    }

    fn skip_spaces(&mut self) {
        self.take_while(|byte| byte == b' ');
    }

    fn key(&mut self) -> Option<&'a [u8]> {
        if !matches!(self.rest.first()?, b'a'..=b'z' | b'*') {
            return None;
        }

        Some(self.take_while(
            |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b'*'),
        ))
    }

    fn bare_item(&mut self) -> Option<BareItem> {
        match self.rest.first()? {
            b'"' => return self.string().map(BareItem::String),
            b'-' | b'0'..=b'9' => self.number()?,
            b'A'..=b'Z' | b'a'..=b'z' | b'*' => self.token(),
            b':' => self.byte_sequence()?,
            b'?' => self.boolean()?,
            b'@' => self.date()?,
            b'%' => self.display_string()?,
            _ => return None,
        }

        Some(BareItem::Other)
    }

    fn string(&mut self) -> Option<String> {
        if !self.take(b'"') {
            return None;
        }

        let mut text = String::new();

        loop {
            let byte = match self.next()? {
                b'"' => return Some(text),
                b'\\' => self.next().filter(|byte| matches!(byte, b'\\' | b'"'))?,
                byte @ 0x20..=0x7E => byte,
                _ => return None,
            };
            text.push(char::from(byte));
        }
    }

    fn number(&mut self) -> Option<()> {
        self.take(b'-');
        let whole = self.digits();

        if whole == 0 || whole > 15 {
            return None;
        }

        if self.take(b'.') {
            let fraction = self.digits();

            if whole > 12 || fraction == 0 || fraction > 3 {
                return None;
            }
        }

        Some(())
    }

    fn digits(&mut self) -> usize {
        self.take_while(|byte| byte.is_ascii_digit()).len()
    }

    fn token(&mut self) {
        self.take_while(|byte| {
            byte.is_ascii_alphanumeric() || b":/!#$%&'*+-.^_`|~".contains(&byte)
        });
    }

    fn byte_sequence(&mut self) -> Option<()> {
        self.take(b':');
        let mut encoded = self.take_while(|byte| byte != b':');

        if !self.take(b':') {
            return None;
        }

        if encoded.len().is_multiple_of(4) {
            for _ in 0..2 {
                encoded = encoded.strip_suffix(b"=").unwrap_or(encoded);
            }
        }

        let is_base64 = encoded.len() % 4 != 1
            && encoded
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'));

        is_base64.then_some(())
    }

    fn boolean(&mut self) -> Option<()> {
        self.take(b'?');

        matches!(self.next()?, b'0' | b'1').then_some(())
    }

    /// Only a date that ends the field is accepted, as in the parser the TypeScript app uses.
    fn date(&mut self) -> Option<()> {
        self.take(b'@');
        self.take(b'-');
        let digits = self.digits();

        (digits > 0 && digits <= 15 && self.rest.is_empty()).then_some(())
    }

    fn display_string(&mut self) -> Option<()> {
        self.take(b'%');

        if !self.take(b'"') {
            return None;
        }

        let mut bytes = Vec::new();

        loop {
            match self.next()? {
                b'"' => return std::str::from_utf8(&bytes).ok().map(|_| ()),
                b'%' => bytes.push(self.lower_hex()? * 16 + self.lower_hex()?),
                byte @ 0x20..=0x7E => bytes.push(byte),
                _ => return None,
            }
        }
    }

    fn lower_hex(&mut self) -> Option<u8> {
        match self.next()? {
            digit @ b'0'..=b'9' => Some(digit - b'0'),
            letter @ b'a'..=b'f' => Some(letter - b'a' + 10),
            _ => None,
        }
    }
}
