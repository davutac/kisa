//! Turns typed text into SQLite search expressions.

use std::sync::LazyLock;

use regex::Regex;

use crate::pattern::compile;
use crate::whitespace::is_space;

/// Turns typed text into an FTS5 MATCH expression.
///
/// Every word run becomes a quoted phrase so punctuation can never be read as FTS5 syntax, and each
/// phrase carries a `*` so the index matches while the word is still being typed: searching for
/// "invoi" finds "invoice". Phrases are separated by a space, which FTS5 reads as AND.
///
/// Returns `None` when nothing tokenizable is left, because an empty MATCH expression is a syntax
/// error rather than a match-everything query.
pub fn to_fts_match_query(text: &str) -> Option<String> {
    // Word runs as `unicode61` sees them: it splits on everything that is not a letter or a digit,
    // so `test@gmail.com` is three tokens in the index and has to become three in the query too.
    static WORD: LazyLock<Regex> = LazyLock::new(|| compile(r"[\p{L}\p{N}]+"));

    let phrases: Vec<String> = text
        .split(is_space)
        .filter_map(|token| {
            let words: Vec<&str> = WORD.find_iter(token).map(|word| word.as_str()).collect();

            (!words.is_empty()).then(|| format!("\"{}\"*", words.join(" ")))
        })
        .collect();

    (!phrases.is_empty()).then(|| phrases.join(" "))
}

/// A `LIKE ... ESCAPE '\'` pattern that matches the value anywhere. The wildcards a user can type,
/// `%` and `_`, are escaped so `50%` searches for the literal text rather than everything.
pub fn to_contains_pattern(value: &str) -> String {
    let mut pattern = String::with_capacity(value.len() + 2);
    pattern.push('%');

    for character in value.chars() {
        if matches!(character, '\\' | '%' | '_') {
            pattern.push('\\');
        }

        pattern.push(character);
    }

    pattern.push('%');

    pattern
}
