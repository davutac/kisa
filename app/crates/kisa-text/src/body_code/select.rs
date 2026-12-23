//! Picks the one number in a text that can be a code.

use std::sync::LazyLock;

use regex::{Match, Regex};

use super::CODE_LABEL;
use crate::pattern::{compile, space};

/// Prefers a labeled code over unrelated numbers. Never chooses between peers.
///
/// Every number looks at all the text before it, so callers bound the text.
pub(super) fn select_number(text: &str) -> Option<Match<'_>> {
    let mut candidate: Option<Match<'_>> = None;
    let mut labeled: Option<Match<'_>> = None;
    let mut ambiguous = false;

    for number in NUMBER.find_iter(text) {
        let digits = number.as_str();

        if is_year(digits) {
            continue;
        }

        let before = &text[..number.start()];
        let after = &text[number.end()..];

        if digits.chars().count() != 6
            || PART_OF_WHAT_PRECEDES.is_match(before)
            || PART_OF_WHAT_FOLLOWS.is_match(after)
        {
            ambiguous = true;
            continue;
        }

        if CODE_LABEL.is_match(before) {
            if labeled.is_some_and(|first| first.as_str() != digits) {
                return None;
            }

            labeled = labeled.or(Some(number));
        }

        let first = *candidate.get_or_insert(number);
        ambiguous |= first.as_str() != digits;
    }

    labeled.or(candidate.filter(|_| !ambiguous))
}

static NUMBER: LazyLock<Regex> = LazyLock::new(|| compile(r"\p{Nd}{4,}"));

/// A word, address, link, order number, price or longer number that runs into the digits.
static PART_OF_WHAT_PRECEDES: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        r"(?:[\p{L}_/@=+-]|[#\p{Sc}][",
        space!(),
        "]*|[0-9][.,:]|[0-9]{3} |https?://[^",
        space!(),
        "]*)$"
    ))
});

static PART_OF_WHAT_FOLLOWS: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        r"^(?:[\p{L}_/@+-]|[",
        space!(),
        r"]*[\p{Sc}%]|[.,:][0-9]| [0-9]{3})"
    ))
});

fn is_year(digits: &str) -> bool {
    digits.len() == 4
        && (digits.starts_with("19") || digits.starts_with("20"))
        && digits.bytes().all(|byte| byte.is_ascii_digit())
}
