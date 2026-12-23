//! Lengths and offsets in UTF-16 code units, which is how the TypeScript app counts and what it
//! stored: every limit on a string and every `mail_body_codes.offset` is in these units.

use std::ops::Range;

/// `text.length`.
pub fn len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Whether `text.length > limit`, reading no further than it takes to tell.
pub fn is_longer_than(text: &str, limit: usize) -> bool {
    text.encode_utf16().nth(limit).is_some()
}

/// `text.slice(range.start, range.end)`, except that a surrogate pair cut by either end is left out
/// whole, where JavaScript would keep half of it.
pub fn slice(text: &str, range: Range<usize>) -> &str {
    let start = byte_at(text, range.start, Cut::After);
    let end = byte_at(text, range.end, Cut::Before);

    text.get(start..end).unwrap_or_default()
}

/// `text.slice(0, limit)`, without half a surrogate pair at the end.
pub fn prefix(text: &str, limit: usize) -> &str {
    slice(text, 0..limit)
}

/// The UTF-16 offset of a byte offset, which must lie on a character boundary of `text`.
pub fn offset_of(text: &str, byte_offset: usize) -> usize {
    len(&text[..byte_offset])
}

/// Which side of a surrogate pair an offset inside it moves to.
#[derive(Clone, Copy)]
enum Cut {
    Before,
    After,
}

/// The byte offset of a UTF-16 offset; past the end is the end.
fn byte_at(text: &str, offset: usize, cut: Cut) -> usize {
    let mut units = 0;

    for (index, character) in text.char_indices() {
        if units >= offset {
            return index;
        }

        units += character.len_utf16();

        if units > offset && matches!(cut, Cut::Before) {
            return index;
        }
    }

    text.len()
}
