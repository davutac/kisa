//! The checks behind every `validate`. A failure never quotes what was refused.

/// A request or value outside its limits. The caller answers a fixed message instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the request is not valid")]
pub struct InvalidRequest;

pub(crate) type Validity = Result<(), InvalidRequest>;

/// A string's length as JavaScript counts it, which every limit in this crate is stated in.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

pub(crate) fn require(condition: bool) -> Validity {
    if condition {
        Ok(())
    } else {
        Err(InvalidRequest)
    }
}

pub(crate) fn at_most(text: &str, max: usize) -> Validity {
    // A UTF-8 string never has fewer bytes than UTF-16 units, so most text needs no count.
    require(text.len() <= max || utf16_len(text) <= max)
}

pub(crate) fn not_empty(text: &str) -> Validity {
    require(!text.is_empty())
}

pub(crate) fn none_empty(texts: &[String]) -> Validity {
    require(texts.iter().all(|text| !text.is_empty()))
}

pub(crate) fn not_empty_if_given(text: Option<&str>) -> Validity {
    text.map_or(Ok(()), not_empty)
}

pub(crate) fn at_most_if_given(text: Option<&str>, max: usize) -> Validity {
    text.map_or(Ok(()), |text| at_most(text, max))
}

/// JavaScript's `\s`, which differs from Rust's whitespace in U+0085 and U+FEFF.
pub(crate) fn is_js_whitespace(character: char) -> bool {
    character == '\u{feff}' || (character != '\u{85}' && character.is_whitespace())
}

/// `^#[0-9a-f]{6}$`, with upper case allowed where the original pattern ignores case.
pub(crate) fn is_hex_color(text: &str, allow_upper_case: bool) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6
            && digits.bytes().all(|byte| {
                matches!(byte, b'0'..=b'9' | b'a'..=b'f')
                    || (allow_upper_case && matches!(byte, b'A'..=b'F'))
            })
    })
}
