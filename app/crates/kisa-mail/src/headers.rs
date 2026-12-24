//! Reading message headers and their encoded words.
//!
//! `MessageHeader` is in [`store`](crate::store), which keeps it.

use std::sync::LazyLock;

use kisa_text::otp::is_otp_header;
use kisa_text::whitespace;
use regex::Regex;

pub use crate::store::MessageHeader;
use crate::text_decoding::{decode_base64, decode_charset, hex_value};

/// More than any real message carries; beyond it the rest is ignored.
const MAX_HEADERS: usize = 1000;

/// Matches `=?charset?B|Q?text?=`, where neither the charset nor the text holds `?` or what
/// JavaScript calls whitespace.
static ENCODED_WORD: LazyLock<Regex> = LazyLock::new(|| {
    let part = r"[^?\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";

    Regex::new(&format!(r"=\?({part}+)\?([BbQq])\?({part}*)\?="))
        .expect("the pattern for encoded words compiles")
});

/// Decodes RFC 2047 encoded words. Whitespace between two encoded words is dropped, and the bytes
/// of neighbouring words in one charset are joined before decoding, because senders split
/// multi-byte characters across words.
pub fn decode_encoded_words(value: &str) -> String {
    if !value.contains("=?") {
        return value.to_owned();
    }

    let mut output = String::with_capacity(value.len());
    let mut read_to = 0;
    let mut pending: Option<(&str, Vec<u8>)> = None;

    for word in ENCODED_WORD.captures_iter(value) {
        let (matched, [charset, encoding, text]) = word.extract();
        let start = word.get(0).map_or(read_to, |found| found.start());
        let between = &value[read_to..start];
        // RFC 2231 allows a language after `*`; it does not change the bytes.
        let charset = charset.split('*').next().unwrap_or_default();
        let mut bytes = decode_word(encoding, text);

        if pending.is_none() || !between.chars().all(is_linear_whitespace) {
            flush_word(&mut output, pending.take());
            output.push_str(between);
        }

        match &mut pending {
            Some((joined, chunks)) if joined.to_lowercase() == charset.to_lowercase() => {
                chunks.append(&mut bytes);
            }
            _ => flush_word(&mut output, pending.replace((charset, bytes))),
        }

        read_to = start + matched.len();
    }

    flush_word(&mut output, pending);
    output.push_str(&value[read_to..]);
    output
}

fn flush_word(output: &mut String, pending: Option<(&str, Vec<u8>)>) {
    if let Some((charset, bytes)) = pending {
        output.push_str(&decode_charset(&bytes, Some(charset)));
    }
}

fn is_linear_whitespace(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\r' | ' ')
}

fn decode_word(encoding: &str, text: &str) -> Vec<u8> {
    if encoding.eq_ignore_ascii_case("b") {
        // Letters outside ASCII belong to neither alphabet and are skipped.
        return decode_base64(text.bytes());
    }

    // Read in UTF-16 units, each cut to a byte, as the cache already holds such words.
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut bytes = Vec::with_capacity(units.len());
    let mut rest = units.as_slice();

    while let [unit, after @ ..] = rest {
        rest = after;

        if *unit == u16::from(b'_') {
            bytes.push(b' ');
        } else if *unit == u16::from(b'=')
            && let Some(value) = parse_escape(after)
        {
            bytes.push(value);
            rest = after.get(2..).unwrap_or_default();
        } else {
            bytes.push(*unit as u8);
        }
    }

    bytes
}

/// The byte of an escape, from the two units after its `=`. As lenient as the `parseInt` that
/// decoded the subjects already cached: one digit is enough, and a sign is taken for one.
fn parse_escape(units: &[u16]) -> Option<u8> {
    let digit = |index: usize| {
        units
            .get(index)
            .and_then(|unit| u8::try_from(*unit).ok())
            .and_then(hex_value)
    };

    match units.first().and_then(|unit| u8::try_from(*unit).ok())? {
        b'+' => digit(1),
        b'-' => digit(1).map(u8::wrapping_neg),
        // `0x` is a prefix with no number after it.
        b'0' if matches!(units.get(1), Some(0x58 | 0x78)) => None,
        _ => {
            let high = digit(0)?;

            Some(digit(1).map_or(high, |low| high << 4 | low))
        }
    }
}

/// A header block read into fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeaderBlock {
    pub headers: Vec<MessageHeader>,
    /// The block held more fields than are read, and some were dropped.
    pub truncated: bool,
}

/// Reads a header block (everything before the first empty line) into unfolded, decoded fields.
/// Bytes that are not valid UTF-8 are replaced, and lines that are not fields are skipped.
pub fn parse_header_block(block: &[u8]) -> HeaderBlock {
    let text = decode_charset(block, Some("utf-8"));
    let mut headers = Vec::new();
    let mut field: Option<(&str, String)> = None;

    for line in text.split_inclusive('\n') {
        let line = line
            .strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .unwrap_or(line);

        if line.is_empty() {
            break;
        }

        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = &mut field {
                value.push_str(line);
            }

            continue;
        }

        headers.extend(field.take().map(finish_field));

        if headers.len() >= MAX_HEADERS {
            // A discarded field could be a second OTP-Token. Never accept one from a truncated
            // block as unique.
            headers.retain(|header| !is_otp_header(&header.name));

            return HeaderBlock {
                headers,
                truncated: true,
            };
        }

        if let Some((name, value)) = line.split_once(':') {
            let name = whitespace::trim_end(name);

            if is_header_name(name) {
                field = Some((name, value.to_owned()));
            }
        }
    }

    headers.extend(field.map(finish_field));

    HeaderBlock {
        headers,
        truncated: false,
    }
}

fn finish_field((name, value): (&str, String)) -> MessageHeader {
    let raw = whitespace::trim(&value);

    MessageHeader {
        name: name.to_owned(),
        // OTP-Token is a structured field. Encoded words have no meaning in it.
        value: if is_otp_header(name) {
            raw.to_owned()
        } else {
            decode_encoded_words(raw)
        },
    }
}

/// Printable ASCII except the colon (RFC 5322 section 2.2).
fn is_header_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Every value of a field, in order.
pub fn header_values<'a>(
    headers: &'a [MessageHeader],
    name: &str,
) -> impl Iterator<Item = &'a str> {
    headers
        .iter()
        .filter(move |header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str())
}

pub fn header_value<'a>(headers: &'a [MessageHeader], name: &str) -> Option<&'a str> {
    header_values(headers, name).next()
}

/// The message ids in a `References`, `In-Reply-To` or `Message-ID` value, in order and without
/// angle brackets. A bare id without brackets is accepted when it is the whole value.
pub fn parse_message_ids(value: Option<&str>) -> Vec<&str> {
    let value = value.unwrap_or_default();
    // An id runs from a `<` to the next `>` with neither bracket nor whitespace between.
    let ids: Vec<&str> = value
        .split('<')
        .skip(1)
        .filter_map(|after| after.split_once('>'))
        .map(|(id, _)| id)
        .filter(|id| is_unbroken(id))
        .collect();

    if ids.is_empty() {
        Some(whitespace::trim(value))
            .filter(|bare| is_unbroken(bare))
            .into_iter()
            .collect()
    } else {
        ids
    }
}

fn is_unbroken(text: &str) -> bool {
    !text.is_empty() && !text.contains(whitespace::is_space)
}
