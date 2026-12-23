//! Decodes the HTML entities that survive into flattened message text.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::pattern::compile;

/// Decodes numeric and common named HTML entities; others stay as written.
///
/// One pass over every form, so a decoded character is never read again as the start of another
/// entity: `&#38;lt;` is the text `&lt;`, not `<`.
pub fn decode_html_entities(text: &str) -> String {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| compile("(?i)&(?:#x([0-9a-f]+)|#([0-9]+)|([a-z]+));"));

    ENTITY
        .replace_all(text, |entity: &Captures<'_>| {
            let decoded = if let Some(digits) = entity.get(1) {
                character(digits.as_str(), 16)
            } else if let Some(digits) = entity.get(2) {
                character(digits.as_str(), 10)
            } else {
                entity.get(3).and_then(|name| named(name.as_str()))
            };

            decoded.map_or_else(|| entity[0].to_owned(), String::from)
        })
        .into_owned()
}

fn named(name: &str) -> Option<char> {
    match name.to_ascii_lowercase().as_str() {
        "amp" => Some('&'),
        "apos" => Some('\''),
        "gt" => Some('>'),
        "lt" => Some('<'),
        "nbsp" => Some(' '),
        "quot" => Some('"'),
        _ => None,
    }
}

/// Zero, surrogate halves, and values past Unicode are not characters.
fn character(digits: &str, radix: u32) -> Option<char> {
    let code = u32::from_str_radix(digits, radix).ok()?;

    char::from_u32(code).filter(|character| *character != '\0')
}
