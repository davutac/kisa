//! What a search is for, in Gmail's way of writing it: `from:ada subject:"two words" lunch`.
//!
//! An operator turns into a filter once something follows it. `from:a` must not at the `a`, or the
//! address could never be completed. Until then it is the *draft*, and the live query counts it in, so
//! that what is found keeps up with the typing.

use crate::nav::{INBOX, is_same_place};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kisa_contracts::{EpochMs, Mailbox, MailboxPlace, SearchField, SearchFilter};

/// Free text of one letter would match nearly everything.
const SHORTEST_TEXT: usize = 2;

/// The operators one can type. Labels belong to their places, so `label:` stays text.
pub(super) const FIELDS: [SearchField; 7] = [
    SearchField::From,
    SearchField::To,
    SearchField::Subject,
    SearchField::After,
    SearchField::Before,
    SearchField::Has,
    SearchField::Is,
];

/// What `is:` takes. Read state belongs to the unread filter, so `is:unread` stays text.
pub(super) const STATES: [&str; 1] = ["starred"];

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Query {
    pub filters: Vec<SearchFilter>,
    /// Everything that is not a filter yet, as it was typed.
    pub text: String,
}

/// The operator being typed, with nothing after its colon perhaps.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Draft {
    pub field: SearchField,
    pub value: String,
}

impl Draft {
    pub fn filter(&self) -> Option<SearchFilter> {
        filter(self.field, &self.value)
    }
}

impl Query {
    pub fn add(&mut self, filter: SearchFilter) {
        let is_same = |other: &SearchFilter| {
            other.field == filter.field && other.value.to_lowercase() == filter.value.to_lowercase()
        };
        if !self.filters.iter().any(is_same) {
            self.filters.push(filter);
        }
    }

    /// Makes filters of the finished operators in the text. The text stays exactly as it was typed
    /// unless there is one.
    pub fn take_filters(&mut self) {
        let end = self.text.len();
        let mut rest = Vec::new();
        let mut found = Vec::new();
        for token in tokens(&self.text) {
            match finished(&token, end) {
                Some(filter) => found.push(filter),
                None => rest.push(token.value),
            }
        }
        if found.is_empty() {
            return;
        }
        let mut text = rest.join(" ");
        if !text.is_empty() && self.text.ends_with(char::is_whitespace) {
            text.push(' ');
        }
        self.text = text;
        for filter in found {
            self.add(filter);
        }
    }

    pub fn draft(&self) -> Option<Draft> {
        let token = tokens(&self.text).pop()?;
        if token.end < self.text.len() {
            return None;
        }
        let (field, value) = split(&token.value)?;
        Some(Draft {
            field,
            value: value.to_owned(),
        })
    }

    /// The text without its last word, which has become something else.
    pub fn drop_draft(&mut self) {
        let mut tokens = tokens(&self.text);
        if tokens.pop().is_none() {
            return;
        }
        let words: Vec<String> = tokens.into_iter().map(|token| token.value).collect();
        self.text = words.join(" ");
        if !self.text.is_empty() {
            self.text.push(' ');
        }
    }

    /// The query as it would be if the draft were finished. Without a value the draft asks nothing.
    pub fn live(&self) -> Self {
        let mut live = self.clone();
        if let Some(draft) = self.draft() {
            live.drop_draft();
            if let Some(filter) = draft.filter() {
                live.add(filter);
            }
        }
        live
    }

    /// Filters alone search at once, and so does an empty query, which finds the newest mail.
    pub fn is_ready(&self) -> bool {
        let length = self.text.trim().encode_utf16().count();
        length == 0 || length >= SHORTEST_TEXT
    }

    pub fn is_empty(&self) -> bool {
        self.filters.is_empty() && self.text.trim().is_empty()
    }

    /// Adds what the view narrows a search to. The Inbox searches all mail but Spam, another place
    /// only itself.
    pub fn within(mut self, place: &MailboxPlace, unread_only: bool) -> Self {
        let value = match place {
            // A label of the user's may have the name of a mailbox.
            MailboxPlace::Label(label) => Some(format!("u:{label}")),
            MailboxPlace::System(Mailbox::Inbox) => None,
            MailboxPlace::System(mailbox) => Some(mailbox.as_str().to_owned()),
        };
        if let Some(value) = value {
            self.add(SearchFilter {
                field: SearchField::Label,
                value,
            });
        }
        if unread_only {
            self.add(SearchFilter {
                field: SearchField::Is,
                value: "unread".to_owned(),
            });
        }
        self
    }

    /// When mail has to have arrived: from the start of the `after:` day, and until that of the
    /// `before:` day. Of several the narrowest counts.
    pub fn received(&self, time_zone: &TimeZone) -> (Option<EpochMs>, Option<EpochMs>) {
        let starts = |field| {
            let days = self.filters.iter().filter(move |of| of.field == field);
            days.filter_map(|of| start_of(&of.value, time_zone))
        };
        (
            starts(SearchField::After).max(),
            starts(SearchField::Before).min(),
        )
    }

    /// Without the filters that [`received`](Self::received) tells of.
    pub fn without_days(mut self) -> Self {
        self.filters
            .retain(|filter| !matches!(filter.field, SearchField::After | SearchField::Before));
        self
    }

    /// As one would type it: the sidebar names the search with it.
    pub fn format(&self) -> String {
        let mut parts: Vec<String> = self.filters.iter().map(format_filter).collect();
        let text = self.text.trim();
        if !text.is_empty() {
            parts.push(text.to_owned());
        }
        parts.join(" ")
    }
}

fn format_filter(filter: &SearchFilter) -> String {
    let field = filter.field.as_str();
    if filter.value.contains(char::is_whitespace) {
        format!("{field}:\"{}\"", filter.value)
    } else {
        format!("{field}:{}", filter.value)
    }
}

/// The scope in words, since the bar cannot show it as filters.
pub(super) fn describe_scope(place: &MailboxPlace, unread_only: bool) -> String {
    let place = if is_same_place(place, &INBOX) {
        "All mail"
    } else {
        crate::nav::place_name(place)
    };
    if unread_only {
        format!("{place} · unread only")
    } else {
        place.to_owned()
    }
}

struct Token {
    value: String,
    /// Just past it, which tells a finished word from one still being typed.
    end: usize,
}

/// Words, where quotes hold one together. A quote without its end runs to the end of the text, as a
/// value does that is only half typed.
fn tokens(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut value = String::new();
    let mut is_quoted = false;
    for (at, letter) in text.char_indices() {
        if letter == '"' {
            is_quoted = !is_quoted;
        } else if !is_quoted && letter.is_whitespace() {
            if !value.is_empty() {
                tokens.push(Token {
                    value: std::mem::take(&mut value),
                    end: at,
                });
            }
        } else {
            value.push(letter);
        }
    }
    if !value.is_empty() {
        tokens.push(Token {
            value,
            end: text.len(),
        });
    }
    tokens
}

fn finished(token: &Token, end: usize) -> Option<SearchFilter> {
    if token.end == end {
        return None;
    }
    let (field, value) = split(&token.value)?;
    filter(field, value)
}

fn split(token: &str) -> Option<(SearchField, &str)> {
    let (name, value) = token.split_once(':')?;
    let name = name.to_lowercase();
    let field = FIELDS.into_iter().find(|field| field.as_str() == name)?;
    Some((field, value))
}

/// A filter from elsewhere, held to what one could type.
pub(super) fn checked(of: &SearchFilter) -> Option<SearchFilter> {
    filter(of.field, &of.value)
}

fn filter(field: SearchField, value: &str) -> Option<SearchFilter> {
    let value = value.trim();
    let value = match field {
        SearchField::After | SearchField::Before => day(value)?.to_string(),
        SearchField::Is if !STATES.contains(&value.to_lowercase().as_str()) => return None,
        _ => value.to_owned(),
    };
    (!value.is_empty()).then_some(SearchFilter { field, value })
}

/// `2026-03-01`, or with slashes as in Gmail. A year or a month alone is its first day.
fn day(value: &str) -> Option<Date> {
    let mut parts = value.split(['-', '/']);
    let year = parts.next().filter(|year| year.len() == 4)?.parse().ok()?;
    let mut next = || parts.next().map_or(Some(1), |part| part.parse().ok());
    let (month, day) = (next()?, next()?);
    if parts.next().is_some() {
        return None;
    }
    Date::new(year, month, day).ok()
}

/// The first moment of a day as filters hold it.
fn start_of(day: &str, time_zone: &TimeZone) -> Option<EpochMs> {
    let day: Date = day.parse().ok()?;
    let start = day.to_zoned_datetime(time_zone.clone()).ok()?;
    Some(start.timestamp().as_millisecond())
}
