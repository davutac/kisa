//! JavaScript's reading of white space and length. The patterns that decide
//! what is a quote, and the limits on them, were written against it, so
//! Rust's slightly different answers would move a cut.

/// JavaScript's `\s` as a regex character class body. Rust's `\s` also takes
/// U+0085 and leaves out U+FEFF.
macro_rules! js_space {
    () => {
        r"\t-\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}"
    };
}

pub(crate) use js_space;

pub(crate) fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// What a JavaScript `.` does not match.
pub(crate) fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

pub(crate) fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

pub(crate) fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

pub(crate) fn is_blank(text: &str) -> bool {
    text.chars().all(is_space)
}

/// Whether a text's JavaScript `length` is above a limit. Reads no further
/// than it must.
pub(crate) fn is_longer_than(text: &str, limit: usize) -> bool {
    // Three bytes at most make one UTF-16 unit, and one byte at least.
    text.len() > limit
        && (text.len() > limit.saturating_mul(3) || text.encode_utf16().count() > limit)
}

/// Adds a piece of text with each run of white space made one space.
pub(crate) fn push_collapsed(target: &mut String, piece: &str) {
    let mut after_space = false;

    for c in piece.chars() {
        if is_space(c) {
            if !after_space {
                target.push(' ');
            }

            after_space = true;
        } else {
            target.push(c);
            after_space = false;
        }
    }
}
