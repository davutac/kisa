//! Turning transfer-encoded bytes of any charset into text.
//!
//! Message text arrives in whatever transfer encoding and character set the sender chose.
//! Everything here is sender-controlled input: malformed data is decoded leniently and never
//! fails.

use std::borrow::Cow;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use kisa_text::whitespace;

const ASCII_LABELS: [&str; 3] = ["ansi_x3.4-1968", "ascii", "us-ascii"];

/// Converts text bytes to a string. Unknown labels fall back to UTF-8, and text labelled ASCII
/// that is really UTF-8 (a common sender mistake) is read as UTF-8 rather than turned into
/// Windows-1252 mojibake.
pub fn decode_charset(bytes: &[u8], charset: Option<&str>) -> String {
    let label = whitespace::trim(charset.unwrap_or_default())
        .trim_matches(['"', '\''])
        .to_lowercase();

    let encoding = if ASCII_LABELS.contains(&label.as_str()) {
        match std::str::from_utf8(bytes) {
            Ok(_) => UTF_8,
            Err(_) => WINDOWS_1252,
        }
    } else {
        // Labels the encoding standard maps to nothing readable (`hz-gb-2312`) count as unknown.
        Encoding::for_label_no_replacement(label.as_bytes()).unwrap_or(UTF_8)
    };

    encoding.decode_with_bom_removal(bytes).0.into_owned()
}

/// Removes a part's `Content-Transfer-Encoding`; unknown encodings pass through.
pub fn decode_transfer_encoding<'a>(bytes: &'a [u8], encoding: Option<&str>) -> Cow<'a, [u8]> {
    let encoding = whitespace::trim(encoding.unwrap_or_default());

    if encoding.eq_ignore_ascii_case("base64") {
        // The URL-safe letters are junk here, where they are letters in an encoded word.
        let standard = bytes
            .iter()
            .copied()
            .filter(|byte| !matches!(byte, b'-' | b'_'));

        Cow::Owned(decode_base64(standard))
    } else if encoding.eq_ignore_ascii_case("quoted-printable") {
        Cow::Owned(decode_quoted_printable(bytes))
    } else {
        Cow::Borrowed(bytes)
    }
}

/// A text part as stored on the server, read as a string.
pub fn decode_text_part(bytes: &[u8], encoding: Option<&str>, charset: Option<&str>) -> String {
    decode_charset(&decode_transfer_encoding(bytes, encoding), charset)
}

/// Decodes base64 as Node's `Buffer` does: either alphabet, anything else skipped, and nothing
/// after the first `=`. A last letter too short for a byte is dropped.
pub(crate) fn decode_base64(text: impl Iterator<Item = u8>) -> Vec<u8> {
    let mut output = Vec::with_capacity(text.size_hint().1.unwrap_or_default() / 4 * 3);
    let mut pending = 0_u32;
    let mut bits = 0;

    for value in text.take_while(|&byte| byte != b'=').filter_map(sextet) {
        pending = pending << 6 | u32::from(value);
        bits += 6;

        if bits >= 8 {
            bits -= 8;
            output.push((pending >> bits) as u8);
        }
    }

    output
}

fn sextet(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

fn decode_quoted_printable(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut rest = bytes;

    while let [byte, after @ ..] = rest {
        rest = match (byte, after) {
            // A soft line break joins two encoded lines.
            (b'=', [b'\r', b'\n', next @ ..] | [b'\n', next @ ..]) => next,
            (b'=', [high, low, next @ ..]) if let Some(value) = hex_pair(*high, *low) => {
                output.push(value);
                next
            }
            // Including an `=` that starts no escape, which is kept as written.
            _ => {
                output.push(*byte);
                after
            }
        };
    }

    output
}

fn hex_pair(high: u8, low: u8) -> Option<u8> {
    Some(hex_value(high)? << 4 | hex_value(low)?)
}

pub(crate) fn hex_value(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}
