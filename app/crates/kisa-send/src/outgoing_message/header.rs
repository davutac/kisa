//! Header values that no text from outside can break out of.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use kisa_text::whitespace;

use super::OutgoingAddress;

/// UTF-8 bytes per encoded word: 52 base64 characters, 64 with its markers, so a word after
/// `Subject: ` still fits the 76 characters RFC 2047 allows.
const ENCODED_WORD_BYTES: usize = 39;
const MAX_PLAIN_HEADER: usize = 900;

pub fn is_sendable_address(address: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty()
            && !part.chars().any(|character| {
                whitespace::is_space(character)
                    || character.is_control()
                    || "\"(),:;<>@[\\]".contains(character)
            })
    };

    address
        .split_once('@')
        .is_some_and(|(local, domain)| is_part(local) && is_part(domain))
}

pub(super) fn is_message_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>')
}

/// RFC 5322 date in UTC.
pub(super) fn rfc5322_date(date: jiff::Timestamp) -> String {
    date.strftime("%a, %d %b %Y %H:%M:%S +0000").to_string()
}

pub(super) fn header_text(value: &str) -> String {
    let cleaned = clean_text(value);

    if fits_plainly(&cleaned) {
        cleaned
    } else {
        encode_words(&cleaned)
    }
}

pub(super) fn address_header(name: &str, addresses: &[OutgoingAddress]) -> Option<String> {
    if addresses.is_empty() {
        return None;
    }

    let addresses: Vec<_> = addresses.iter().map(format_address).collect();

    Some(format!("{name}: {}", addresses.join(",\r\n ")))
}

fn format_address(OutgoingAddress { address, name }: &OutgoingAddress) -> String {
    let phrase = clean_text(name.as_deref().unwrap_or_default());

    if phrase.is_empty() {
        address.clone()
    } else if fits_plainly(&phrase) {
        let escaped = phrase.replace('\\', "\\\\").replace('"', "\\\"");

        format!("\"{escaped}\" <{address}>")
    } else {
        // An encoded name fills its line, so the address goes on the next one.
        format!("{}\r\n <{address}>", encode_words(&phrase))
    }
}

/// `name="value"` for ASCII, RFC 2231 `name*=UTF-8''…` otherwise.
pub(super) fn parameter(name: &str, value: &str) -> String {
    let cleaned = clean_text(value).replace(['/', '\\'], "_");

    if is_plain_ascii(&cleaned) {
        return format!("{name}=\"{}\"", cleaned.replace('"', "_"));
    }

    let mut encoded = format!("{name}*=UTF-8''");

    for byte in cleaned.bytes() {
        if is_word(byte) || b"!#$&+.^`|~-".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }

    encoded
}

pub(super) fn safe_media_type(media_type: &str) -> String {
    let cleaned = clean_text(media_type).to_lowercase();

    if is_media_type(&cleaned) {
        cleaned
    } else {
        "application/octet-stream".to_owned()
    }
}

/// `type/subtype`, each a run of the characters a media type may have.
pub(crate) fn is_media_type(value: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| is_word(byte) || b"!#$&+.^-".contains(&byte))
    };

    value
        .split_once('/')
        .is_some_and(|(kind, subtype)| is_part(kind) && is_part(subtype))
}

/// A content id as written, without brackets, if it is safe in a header.
pub(super) fn safe_content_id(content_id: &str) -> Option<&str> {
    let id = whitespace::trim(content_id);
    let id = id.strip_prefix('<').unwrap_or(id);
    let id = id.strip_suffix('>').unwrap_or(id);
    let is_made_of = |part: &str, punctuation: &[u8]| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| is_word(byte) || punctuation.contains(&byte))
    };
    let is_safe = match id.split_once('@') {
        Some((local, domain)) => is_made_of(local, b"%+.-") && is_made_of(domain, b".-"),
        None => is_made_of(id, b"%+.-"),
    };

    is_safe.then_some(id)
}

/// Header text on one line, with no control characters left in it.
fn clean_text(value: &str) -> String {
    let mut cleaned = String::with_capacity(value.len());
    let mut was_control = false;

    for character in value.chars() {
        let is_control = character.is_ascii_control();

        if !is_control {
            cleaned.push(character);
        } else if !was_control {
            cleaned.push(' ');
        }

        was_control = is_control;
    }

    whitespace::trim(&cleaned).to_owned()
}

fn fits_plainly(cleaned: &str) -> bool {
    is_plain_ascii(cleaned) && cleaned.len() <= MAX_PLAIN_HEADER
}

fn is_plain_ascii(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' '..=b'~'))
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// RFC 2047 encoded words, split on characters and folded one per line.
fn encode_words(text: &str) -> String {
    let mut words = Vec::new();
    let mut start = 0;

    for (at, character) in text.char_indices() {
        if at + character.len_utf8() - start > ENCODED_WORD_BYTES {
            words.push(&text[start..at]);
            start = at;
        }
    }

    words.push(&text[start..]);

    let words: Vec<_> = words
        .into_iter()
        .map(|word| format!("=?UTF-8?B?{}?=", BASE64.encode(word)))
        .collect();

    words.join("\r\n ")
}
