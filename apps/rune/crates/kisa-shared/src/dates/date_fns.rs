//! `format` of date-fns 4 with its English locale, which template variables such as
//! `{{date:dd.MM.yyyy}}` are written for.
//!
//! What a pattern gives ends up in mail people send, so this covers every token date-fns has, and
//! refuses what it refuses.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use kisa_contracts::EpochMs;

use super::timestamp;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// The letters that may be followed by `o` to give an ordinal.
const ORDINAL_LETTERS: &str = "yYQqMLwIdDecihHKkms";

/// A pattern with a letter date-fns does not know, or one of the tokens it refuses because they
/// are nearly always a mistake for another (`YYYY` for `yyyy`, `DD` for `dd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnsupportedPattern;

pub(crate) fn format_pattern(
    at: EpochMs,
    time_zone: &TimeZone,
    pattern: &str,
) -> Result<String, UnsupportedPattern> {
    let moment = Moment::new(at, time_zone);
    let mut written = String::new();

    // JavaScript's `match` finds nothing in an empty text, or one of line breaks alone.
    if pattern.chars().all(is_line_break) {
        return Err(UnsupportedPattern);
    }

    for token in tokens(&expand_long_formats(pattern)) {
        match token {
            Token::Text(text) => written.push_str(&text),
            Token::Field(letter, length) => {
                written.push_str(&moment.field(letter, length).ok_or(UnsupportedPattern)?);
            }
            Token::Ordinal(letter) => {
                written.push_str(&ordinal(moment.number(letter).ok_or(UnsupportedPattern)?));
            }
        }
    }

    Ok(written)
}

/// What `.` does not match in JavaScript. date-fns loses these from a pattern, except in quotes.
fn is_line_break(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The length of the quoted text `rest` starts with, quotes included. A doubled quote inside does
/// not end it, and an unclosed one runs to the end.
fn quoted_length(rest: &str) -> usize {
    let mut position = 1;

    while let Some(character) = rest[position..].chars().next() {
        if character != '\'' {
            position += character.len_utf8();
        } else if rest[position..].starts_with("''") {
            position += 2;
        } else {
            return position + 1;
        }
    }

    position
}

/// The length of the run of `letter` that `rest` starts with. Letters are ASCII.
fn run_length(rest: &str, letter: char) -> usize {
    rest.len() - rest.trim_start_matches(letter).len()
}

/// Replaces `P`, `p` and their combinations with the English patterns they stand for.
fn expand_long_formats(pattern: &str) -> String {
    let mut expanded = String::new();
    let mut rest = pattern;

    while let Some(character) = rest.chars().next() {
        let length = match character {
            '\'' if rest.starts_with("''") => 2,
            '\'' => quoted_length(rest),
            'P' | 'p' => {
                let dates = run_length(rest, 'P');
                let times = run_length(&rest[dates..], 'p');
                expanded.push_str(&long_format(dates, times));
                rest = &rest[dates + times..];
                continue;
            }
            other => other.len_utf8(),
        };
        let (token, remaining) = rest.split_at(length);

        if !is_line_break(character) {
            expanded.push_str(token);
        }

        rest = remaining;
    }

    expanded
}

fn long_format(dates: usize, times: usize) -> String {
    let date = match dates {
        0 => "",
        1 => "MM/dd/yyyy",
        2 => "MMM d, y",
        3 => "MMMM do, y",
        _ => "EEEE, MMMM do, y",
    };
    let time = match times {
        0 => "",
        1 => "h:mm a",
        2 => "h:mm:ss a",
        3 => "h:mm:ss a z",
        _ => "h:mm:ss a zzzz",
    };
    let between = match (dates, times) {
        (0, _) | (_, 0) => "",
        (1 | 2, _) => ", ",
        _ => " 'at' ",
    };

    format!("{date}{between}{time}")
}

enum Token {
    Text(String),
    /// A letter and how often it is repeated.
    Field(char, usize),
    Ordinal(char),
}

fn tokens(pattern: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = pattern;

    while let Some(character) = rest.chars().next() {
        let length = if rest.starts_with("''") {
            tokens.push(Token::Text("'".to_owned()));
            2
        } else if character == '\'' {
            let length = quoted_length(rest);
            let quoted = &rest[1..length];
            let text = quoted.strip_suffix('\'').unwrap_or(quoted);
            tokens.push(Token::Text(text.replace("''", "'")));
            length
        } else if character.is_ascii_alphabetic() {
            if ORDINAL_LETTERS.contains(character) && rest[1..].starts_with('o') {
                tokens.push(Token::Ordinal(character));
                2
            } else {
                let length = run_length(rest, character);
                tokens.push(Token::Field(character, length));
                length
            }
        } else {
            if !is_line_break(character) {
                tokens.push(Token::Text(character.to_string()));
            }

            character.len_utf8()
        };

        rest = &rest[length..];
    }

    tokens
}

/// One moment, taken apart in a time zone.
struct Moment {
    milliseconds: i64,
    local: DateTime,
    /// Minutes east of Greenwich.
    offset: i64,
}

impl Moment {
    fn new(at: EpochMs, time_zone: &TimeZone) -> Self {
        let timestamp = timestamp(at);
        let offset = time_zone.to_offset(timestamp);

        Self {
            milliseconds: timestamp.as_millisecond(),
            local: offset.to_datetime(timestamp),
            offset: i64::from(offset.seconds() / 60),
        }
    }

    /// The number a letter gives, where it gives one.
    fn number(&self, letter: char) -> Option<i64> {
        let date = self.local.date();
        let hour = i64::from(self.local.hour());
        let weekday = i64::from(date.weekday().to_sunday_zero_offset());
        let year = i64::from(date.year());

        Some(match letter {
            // Year 0 is 1 BC.
            'y' if year > 0 => year,
            'y' => 1 - year,
            'u' => year,
            'Y' => sunday_week(date).0,
            'R' => i64::from(date.iso_week_date().year()),
            'Q' | 'q' => (i64::from(date.month()) + 2) / 3,
            'M' | 'L' => i64::from(date.month()),
            'w' => sunday_week(date).1,
            'I' => i64::from(date.iso_week_date().week()),
            'd' => i64::from(date.day()),
            'D' => i64::from(date.day_of_year()),
            'e' | 'c' => weekday + 1,
            'i' if weekday == 0 => 7,
            'i' => weekday,
            'h' => (hour + 11) % 12 + 1,
            'H' => hour,
            'K' => hour % 12,
            'k' if hour == 0 => 24,
            'k' => hour,
            'm' => i64::from(self.local.minute()),
            's' => i64::from(self.local.second()),
            't' => self.milliseconds / 1000,
            'T' => self.milliseconds,
            _ => return None,
        })
    }

    /// A letter repeated `length` times; `None` when date-fns refuses it.
    fn field(&self, letter: char, length: usize) -> Option<String> {
        let date = self.local.date();
        let month = MONTHS[usize::from(date.month().unsigned_abs()) - 1];
        let weekday = WEEKDAYS[super::locale::weekday(date.weekday())];
        let padded = || self.number(letter).map(|number| pad(number, length));

        match letter {
            'Y' if matches!(length, 2 | 4) => None,
            'D' if length <= 2 => None,
            'y' if length == 2 => Some(pad(self.number('y')? % 100, 2)),
            'M' | 'L' if length > 2 => Some(match length {
                3 => month[..3].to_owned(),
                5 => month[..1].to_owned(),
                _ => month.to_owned(),
            }),
            'Q' | 'q' if length > 2 => {
                let quarter = self.number('Q')?;

                Some(match length {
                    3 => format!("Q{quarter}"),
                    5 => quarter.to_string(),
                    _ => format!("{} quarter", ordinal(quarter)),
                })
            }
            'E' => Some(weekday_name(weekday, length.max(3))),
            'e' | 'c' | 'i' if length > 2 => Some(weekday_name(weekday, length)),
            'G' => Some(self.era(length).to_owned()),
            'a' | 'b' => Some(self.half_of_day(letter, length)),
            'B' => Some(
                match self.local.hour() {
                    17.. => "in the evening",
                    12.. => "in the afternoon",
                    4.. => "in the morning",
                    _ => "at night",
                }
                .to_owned(),
            ),
            'S' => {
                // More than three digits are zeros: a date holds milliseconds.
                let digits = format!("{:03}", self.local.millisecond());

                Some(if length <= 3 {
                    digits[..length].to_owned()
                } else {
                    format!("{digits}{}", "0".repeat(length - 3))
                })
            }
            'X' if self.offset == 0 => Some("Z".to_owned()),
            'X' | 'x' => Some(match length {
                1 if self.offset % 60 == 0 => self.offset_text("", false),
                1 | 2 | 4 => self.offset_text("", true),
                _ => self.offset_text(":", true),
            }),
            'O' | 'z' if length <= 3 => Some(self.short_offset()),
            'O' | 'z' => Some(format!("GMT{}", self.offset_text(":", true))),
            _ => padded(),
        }
    }

    fn era(&self, length: usize) -> &'static str {
        match (length, self.local.year() > 0) {
            (1..=3, true) => "AD",
            (1..=3, false) => "BC",
            (5, true) => "A",
            (5, false) => "B",
            (_, true) => "Anno Domini",
            (_, false) => "Before Christ",
        }
    }

    /// `a`, or `b`, which also names noon and midnight for the whole of their hour.
    fn half_of_day(&self, letter: char, length: usize) -> String {
        let hour = self.local.hour();

        match (letter, hour) {
            ('b', 12) if length == 5 => return "n".to_owned(),
            ('b', 0) if length == 5 => return "mi".to_owned(),
            ('b', 12) => return "noon".to_owned(),
            ('b', 0) => return "midnight".to_owned(),
            _ => {}
        }

        match (length, hour < 12) {
            (1 | 2, true) => "AM",
            (1 | 2, false) => "PM",
            (3, true) => "am",
            (3, false) => "pm",
            (5, true) => "a",
            (5, false) => "p",
            (_, true) => "a.m.",
            (_, false) => "p.m.",
        }
        .to_owned()
    }

    fn offset_sign(&self) -> char {
        if self.offset < 0 { '-' } else { '+' }
    }

    fn offset_text(&self, separator: &str, with_minutes: bool) -> String {
        let minutes = self.offset.abs();
        let hours = format!("{}{:02}", self.offset_sign(), minutes / 60);

        if with_minutes {
            format!("{hours}{separator}{:02}", minutes % 60)
        } else {
            hours
        }
    }

    fn short_offset(&self) -> String {
        let minutes = self.offset.abs();
        let hours = format!("GMT{}{}", self.offset_sign(), minutes / 60);

        if minutes % 60 == 0 {
            hours
        } else {
            format!("{hours}:{:02}", minutes % 60)
        }
    }
}

fn weekday_name(name: &str, length: usize) -> String {
    match length {
        3 => &name[..3],
        5 => &name[..1],
        6 => &name[..2],
        _ => name,
    }
    .to_owned()
}

/// The week a day is in, by American rules: weeks start on Sunday, and the one holding 1 January
/// is the year's first.
fn sunday_week(date: Date) -> (i64, i64) {
    let year = i64::from(date.year());
    let days_to_saturday = 6 - i64::from(date.weekday().to_sunday_zero_offset());
    let january_first = i64::from(date.first_of_year().weekday().to_sunday_zero_offset());
    let day_of_year = i64::from(date.day_of_year());

    if day_of_year + days_to_saturday > i64::from(date.days_in_year()) {
        return (year + 1, 1);
    }

    (year, (day_of_year - 1 + january_first) / 7 + 1)
}

fn pad(number: i64, width: usize) -> String {
    let sign = if number < 0 { "-" } else { "" };

    format!("{sign}{:0width$}", number.unsigned_abs())
}

fn ordinal(number: i64) -> String {
    let suffix = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };

    format!("{number}{suffix}")
}
