//! Finds a sign-in code in the text of a message that has no `OTP-Token` header.
//!
//! It prefers no code over a wrong one. Everything it reads was written by the sender, so both
//! detection and the later read at click time are bounded, and neither scans a mailbox.

mod select;
mod visible;

use std::sync::LazyLock;

use regex::Regex;

use crate::one_time_code::OneTimeCode;
use crate::pattern::{compile, space, word};
use crate::utf16;
use crate::whitespace::trim;
use select::select_number;
use visible::visible_body;

/// The most text, in UTF-16 units, a message with a code can have.
pub const MAX_CODE_TEXT: usize = 1600;
const MAX_CODE_SUBJECT: usize = 256;
const MAX_CODE_HTML: usize = 64 * 1024;

/// Where in `text` the message's code starts, in UTF-16 units, which is how it is stored. `text` is
/// the plain rendition used for local search; `html` is what it was made from, if anything.
pub fn find_body_code(subject: &str, text: &str, html: Option<&str>) -> Option<usize> {
    if utf16::is_longer_than(text, MAX_CODE_TEXT)
        || utf16::is_longer_than(subject, MAX_CODE_SUBJECT)
        || html.is_some_and(|html| utf16::is_longer_than(html, MAX_CODE_HTML))
        || !has_six_digits(text)
    {
        return None;
    }

    let found = select_number(text)?;
    let digits = found.as_str();
    let in_subject = select_number(subject).is_some_and(|number| number.as_str() == digits);

    if !in_subject && FOUR_DIGITS.is_match(subject) {
        return None;
    }

    let body = visible_body(text, digits, html)?;
    let matches_layout = in_subject || body.emphasized || is_between_paragraphs(&body.text, digits);

    (matches_layout || has_code_hint(subject, &body.text))
        .then(|| utf16::offset_of(text, found.start()))
}

/// The code at an offset from [`find_body_code`], if the text still leads to it.
pub fn read_body_code(text: &str, offset: usize) -> Option<OneTimeCode> {
    // No offset is ever stored for a longer text.
    if utf16::is_longer_than(text, MAX_CODE_TEXT) {
        return None;
    }

    select_number(text)
        .filter(|number| utf16::offset_of(text, number.start()) == offset)
        .map(|number| OneTimeCode::new(number.as_str()))
}

/// Whether the words suggest a sign-in code, so that a preview must not show the numbers.
pub fn has_code_hint(subject: &str, text: &str) -> bool {
    SIGN_IN_SUBJECT.is_match(subject) || CODE_PHRASE.is_match(subject) || CODE_PHRASE.is_match(text)
}

/// Whether six digits stand together, in any script. A longer run counts.
pub fn has_six_digits(text: &str) -> bool {
    static SIX_DIGITS: LazyLock<Regex> = LazyLock::new(|| compile(r"\p{Nd}{6}"));

    SIX_DIGITS.is_match(text)
}

static FOUR_DIGITS: LazyLock<Regex> = LazyLock::new(|| compile(r"\p{Nd}{4}"));

/// "Sign in" is common in footers. In the body a code phrase is required.
static SIGN_IN_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        r"(?i)(?:^|\P{L})",
        "(?:sign[ -]?in|log[ -]?in|verify|verification|authentication|anmeldung|bestätigung|giriş)",
        r"(?:\P{L}|$)"
    ))
});

/// Phrases that must stand as whole words.
macro_rules! word_phrases {
    () => {
        concat!(
            "(?:otp|passcode|one[ -]time password|",
            "(?:your|sign[ -]?in|log[ -]?in|one[ -]time|verification|authentication|security|",
            "confirmation|access)[",
            space!(),
            "]+code|bestätigungscode|anmeldecode|doğrulama kodu)"
        )
    };
}

/// Phrases in scripts whose letters JavaScript's `\b` never saw as words.
macro_rules! other_phrases {
    () => {
        "رمز (?:الدخول|التحقق)|認証|验证码|驗證碼"
    };
}

static CODE_PHRASE: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        "(?i)(?:^|[^",
        word!(),
        "])",
        word_phrases!(),
        "(?:[^",
        word!(),
        "]|$)|",
        other_phrases!()
    ))
});

/// A code phrase that ends the text, so a number after it is what the phrase names. What may stand
/// between the two never starts with a word character, so the phrase needs no check after it.
static CODE_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        "(?i)(?:(?:^|[^",
        word!(),
        "])",
        word_phrases!(),
        "|",
        other_phrases!(),
        ")(?:[",
        space!(),
        "]+is)?(?:[",
        space!(),
        "]*[:：-])?[",
        space!(),
        "]*$"
    ))
});

/// The code alone on a line, with a line of words right before and after it.
fn is_between_paragraphs(text: &str, digits: &str) -> bool {
    let lines: Vec<&str> = text
        .split(['\r', '\n'])
        .map(trim)
        .filter(|line| !line.is_empty())
        .collect();

    lines
        .windows(3)
        .any(|lines| lines[1] == digits && has_letter(lines[0]) && has_letter(lines[2]))
}

fn has_letter(text: &str) -> bool {
    static LETTER: LazyLock<Regex> = LazyLock::new(|| compile(r"\p{L}"));

    LETTER.is_match(text)
}
