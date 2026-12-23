//! JavaScript's idea of whitespace, shared by its `\s`, `trim` and `split(/\s+/u)`.
//!
//! It differs from [`char::is_whitespace`] in two characters: U+FEFF counts and U+0085 does not.

pub fn is_space(character: char) -> bool {
    match character {
        '\u{FEFF}' => true,
        '\u{85}' => false,
        other => other.is_whitespace(),
    }
}

/// `String.prototype.trim`.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `String.prototype.trimEnd`.
pub fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `text.replaceAll(/\s+/gu, " ").trim()`.
pub fn collapse(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());

    for word in text.split(is_space).filter(|word| !word.is_empty()) {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }

        collapsed.push_str(word);
    }

    collapsed
}
