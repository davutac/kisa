//! Who a quoted message is from, as far as the lines above it say.

use std::sync::LazyLock;

use regex::Regex;

use super::headers::{
    is_original_message_line, is_outlook_from_line, is_outlook_rule, is_outlook_sent_line,
    is_quote_header_line, is_wrapped_attribution,
};
use crate::address::first_address;
use crate::js_text::{is_blank, is_space, trim};
use crate::pattern;

/// How many lines of a quote its header is looked for in.
pub(crate) const QUOTE_HEADER_LINES: usize = 6;

/// Private to the reader: its `Debug` output says only what was found.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct QuoteSender {
    pub email: Option<String>,
    pub name: Option<String>,
    /// The quote's header in its own words: its attribution line, or the From
    /// and Sent fields of an Outlook header.
    pub attribution: Option<String>,
}

impl std::fmt::Debug for QuoteSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuoteSender")
            .field("has_email", &self.email.is_some())
            .field("has_name", &self.name.is_some())
            .field("has_attribution", &self.attribution.is_some())
            .finish()
    }
}

/// Words that sit between a date and a name without being part of either.
const NOT_A_NAME: [&str; 7] = ["AM", "PM", "UHR", "GMT", "UTC", "CET", "CEST"];

/// Parts of a family name that are written in lower case.
const NAME_PARTICLES: [&str; 15] = [
    "al", "bin", "da", "de", "del", "den", "der", "di", "du", "la", "le", "ten", "ter", "van",
    "von",
];

static NAME_WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\p{Lu}[\p{L}\p{M}.'’-]*$"));

/// Nothing, or a word in lower case.
static FOLLOWS_NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:\p{Ll}[\p{L}\p{M}]*)?$"));

const MAX_NAME_WORDS: usize = 4;

fn without_name_punctuation(word: &str) -> &str {
    word.trim_start_matches(['<', '(', '"', '\'', '[', '*'])
        .trim_end_matches(['>', ')', '"', '\'', ']', ',', ':', ';', '*'])
}

fn is_name_word(word: &str) -> bool {
    NAME_WORD.is_match(word) && !NOT_A_NAME.contains(&word.to_uppercase().as_str())
}

/// The name a run of text ends with: its last capitalized words, as in
/// "On Wed, Nov 26, 2026 at 12:17 PM Jonas Aalto". A guess, for a label.
fn trailing_name(text: &str) -> Option<String> {
    let mut words = text
        .rsplit(is_space)
        .filter(|word| !word.is_empty())
        .peekable();

    // What follows the name is not part of it: "wrote", "a écrit", a bracket.
    // Only such words are passed over, so a date is never read as a name.
    while words
        .next_if(|word| FOLLOWS_NAME.is_match(without_name_punctuation(word)))
        .is_some()
    {}

    let mut name: Vec<&str> = Vec::new();

    for raw in words {
        if name.len() == MAX_NAME_WORDS {
            break;
        }

        let word = without_name_punctuation(raw);
        let is_particle = !name.is_empty() && NAME_PARTICLES.contains(&word);

        // A comma before the name ends what came before it, such as a weekday.
        if (!is_name_word(word) && !is_particle) || (!name.is_empty() && raw.ends_with(',')) {
            break;
        }

        name.push(word);
    }

    while name
        .last()
        .is_some_and(|word| NAME_PARTICLES.contains(word))
    {
        name.pop();
    }

    name.reverse();

    (!name.is_empty()).then(|| name.join(" "))
}

fn sender_from_field(from: &str, sent: Option<&str>) -> QuoteSender {
    // The first colon ends the field's name.
    let value = trim(
        from.split_once([':', '：'])
            .map_or(from, |(_, value)| value),
    );

    let found = first_address(value);

    let before = found
        .as_ref()
        .map_or(value, |address| &value[..address.start]);

    let name: String = before
        .strip_suffix("[mailto:")
        .unwrap_or(before)
        .chars()
        .filter(|c| !matches!(c, '<' | '"' | '\'' | '*' | '[' | ']'))
        .collect();

    let name = trim(&name);

    QuoteSender {
        attribution: Some(match sent {
            Some(sent) => format!("{from} · {sent}"),
            None => from.to_owned(),
        }),
        email: found.map(|address| address.address.to_owned()),
        name: (!name.is_empty() && !name.contains('@')).then(|| name.to_owned()),
    }
}

fn sender_from_attribution(line: &str) -> QuoteSender {
    let found = first_address(line);

    QuoteSender {
        // A quote that opens with no header has only its first quoted line here.
        attribution: (is_quote_header_line(line) || line.ends_with(':')).then(|| line.to_owned()),
        name: trailing_name(
            found
                .as_ref()
                .map_or(line, |address| &line[..address.start]),
        ),
        email: found.map(|address| address.address.to_owned()),
    }
}

/// Who a quoted message is from, as far as its first lines say: the address
/// and name in its attribution, or in the From field of an Outlook header.
#[must_use]
pub fn parse_quote_sender<S: AsRef<str>>(lines: &[S]) -> QuoteSender {
    let head: Vec<&str> = lines
        .iter()
        .map(AsRef::as_ref)
        .take(QUOTE_HEADER_LINES * 2)
        .filter(|line| !is_blank(line))
        .take(QUOTE_HEADER_LINES)
        .map(trim)
        .collect();

    let first = head.first().copied().unwrap_or("");
    let second = head.get(1).copied().unwrap_or("");

    // Under a rule or a separator the sender is in the From field. An
    // attribution names its sender itself, wrapped onto a second line or not.
    if let Some(from) = head.iter().copied().find(|line| is_outlook_from_line(line))
        && (from == first || is_outlook_rule(first) || is_original_message_line(first))
    {
        return sender_from_field(
            from,
            head.iter().copied().find(|line| is_outlook_sent_line(line)),
        );
    }

    if is_wrapped_attribution(first, second) {
        sender_from_attribution(&format!("{first} {second}"))
    } else {
        sender_from_attribution(first)
    }
}
