//! The one-line previews shown in lists.

use crate::whitespace::is_space;

const SNIPPET_LENGTH: usize = 200;

/// The list snippet: the start of the message's text, whitespace collapsed.
pub fn to_snippet(text: &str) -> String {
    to_preview(text, SNIPPET_LENGTH)
}

/// Collapses whitespace and keeps the first `limit` UTF-16 units, never half a surrogate pair.
///
/// It stops reading at the limit, because the text can be a whole message body.
pub fn to_preview(text: &str, limit: usize) -> String {
    let mut preview = String::new();
    let mut remaining = limit;
    let mut after_space = false;

    for character in text.chars() {
        if is_space(character) {
            after_space = !preview.is_empty();
            continue;
        }

        if after_space && remaining > 0 {
            preview.push(' ');
            remaining -= 1;
        }

        after_space = false;

        let units = character.len_utf16();

        if units > remaining {
            break;
        }

        preview.push(character);
        remaining -= units;
    }

    preview
}
