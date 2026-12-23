//! Reads a date as people type it. The rules are ui-sdk's `parseDate`: a
//! scheduled email goes out on the day this says, so what is ambiguous or
//! incomplete is no date rather than a guess.

use rune_headless::date_time::{DateLabels, DateOrder, DateValue};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Year,
    Month,
    Day,
}

/// `order` is how the system writes dates; `today` gives the year where none
/// is typed, and the century of a year of two digits.
pub(crate) fn read(
    text: &str,
    order: DateOrder,
    labels: &DateLabels,
    today: DateValue,
) -> Option<DateValue> {
    let text = text.trim();
    if let Some(date) = iso(text) {
        return Some(date);
    }
    let mut numbers = Vec::new();
    let mut month = None;
    for token in tokens(text) {
        if token.bytes().all(|byte| byte.is_ascii_digit()) {
            numbers.push(token);
        } else {
            let named = month_named(token, labels)?;
            if month.replace(named).is_some() {
                return None;
            }
        }
    }
    let fields = match order {
        DateOrder::Mdy => [Part::Month, Part::Day, Part::Year],
        DateOrder::Dmy => [Part::Day, Part::Month, Part::Year],
        _ => [Part::Year, Part::Month, Part::Day],
    };
    let without = |left_out: Part| fields.into_iter().filter(move |part| *part != left_out);

    if let Some(month) = month {
        let mut year = None;
        let mut day = None;
        let named = match numbers.len() {
            1 => vec![Part::Day],
            2 => without(Part::Month).collect(),
            _ => return None,
        };
        for (part, digits) in named.into_iter().zip(numbers) {
            *(if part == Part::Day {
                &mut day
            } else {
                &mut year
            }) = Some(digits);
        }
        return date(year, month, day?, today);
    }
    let (mut year, mut month, mut day) = (None, None, None);
    let mut take = |part: Part, digits| match part {
        Part::Year => year = Some(digits),
        Part::Month => month = Some(digits),
        Part::Day => day = Some(digits),
    };
    match numbers[..] {
        // No separators: 161026 or 16102026.
        [digits] if digits.len() == 6 || digits.len() == 8 => {
            let mut rest = digits;
            for part in fields {
                let length = if part == Part::Year {
                    digits.len() - 4
                } else {
                    2
                };
                let (head, tail) = rest.split_at(length);
                take(part, head);
                rest = tail;
            }
        }
        [_, _] => without(Part::Year)
            .zip(numbers)
            .for_each(|(part, digits)| take(part, digits)),
        [_, _, _] => fields
            .into_iter()
            .zip(numbers)
            .for_each(|(part, digits)| take(part, digits)),
        _ => return None,
    }
    date(year, month?.parse().ok()?, day?, today)
}

fn iso(text: &str) -> Option<DateValue> {
    let digits = |part: &str, length: usize| {
        part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    (parts.next().is_none() && digits(year, 4) && digits(month, 2) && digits(day, 2))
        .then(|| DateValue::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?))
        .flatten()
}

/// Runs of digits and runs of letters; everything else parts them.
fn tokens(text: &str) -> Vec<&str> {
    let kind = |c: char| {
        if c.is_numeric() {
            1
        } else if c.is_alphabetic() {
            2
        } else {
            0
        }
    };
    let mut found = Vec::new();
    let mut start = 0;
    let mut before = 0;
    for (at, c) in text.char_indices() {
        let now = kind(c);
        if now != before {
            if before != 0 {
                found.push(&text[start..at]);
            }
            start = at;
            before = now;
        }
    }
    if before != 0 {
        found.push(&text[start..]);
    }
    found
}

fn month_named(word: &str, labels: &DateLabels) -> Option<u8> {
    let word = word.to_lowercase();
    let plain = |name: &str| name.trim_end_matches('.').to_lowercase();
    let exact = (1..=12).find(|&month| {
        plain(labels.month_name(month)) == word || plain(labels.month_short_name(month)) == word
    });
    // As much of the name as leaves one month it can be.
    exact.or_else(|| {
        let mut fits = (1..=12).filter(|&month| plain(labels.month_name(month)).starts_with(&word));
        let only = fits.next().filter(|_| word.chars().count() >= 3);
        only.filter(|_| fits.next().is_none())
    })
}

fn date(year: Option<&str>, month: u8, day: &str, today: DateValue) -> Option<DateValue> {
    let year = match year {
        None => today.year(),
        Some(digits) => full_year(digits, today.year())?,
    };
    DateValue::new(year, month, day.parse().ok()?)
}

/// Two digits are the year in the hundred that end twenty years from now.
fn full_year(digits: &str, now: i32) -> Option<i32> {
    let year: i32 = digits.parse().ok()?;
    match digits.len() {
        1 | 2 => {
            let last = now + 20;
            Some(last - (last - year).rem_euclid(100))
        }
        4 => Some(year),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(text: &str, order: DateOrder, year_now: i32) -> Option<(i32, u8, u8)> {
        let today = DateValue::new(year_now, 1, 1).expect("a date");
        read(text, order, &DateLabels::default(), today)
            .map(|date| (date.year(), date.month(), date.day()))
    }

    #[test]
    fn the_systems_order_decides_which_number_is_the_month() {
        assert_eq!(
            reads("10/16/2026", DateOrder::Mdy, 2026),
            Some((2026, 10, 16))
        );
        assert_eq!(
            reads("16.10.2026", DateOrder::Dmy, 2026),
            Some((2026, 10, 16))
        );
        assert_eq!(reads("3/4/2026", DateOrder::Mdy, 2026), Some((2026, 3, 4)));
        assert_eq!(reads("3/4/2026", DateOrder::Dmy, 2026), Some((2026, 4, 3)));
        assert_eq!(
            reads("16102026", DateOrder::Dmy, 2026),
            Some((2026, 10, 16))
        );
        // An ISO date is never in doubt.
        assert_eq!(
            reads("2026-03-04", DateOrder::Dmy, 2026),
            Some((2026, 3, 4))
        );
    }

    #[test]
    fn a_missing_or_short_year_is_near_today() {
        assert_eq!(
            reads("October 16", DateOrder::Mdy, 2026),
            Some((2026, 10, 16))
        );
        assert_eq!(
            reads("16 oct 2027", DateOrder::Dmy, 2026),
            Some((2027, 10, 16))
        );
        assert_eq!(
            reads("16.10.70", DateOrder::Dmy, 2026),
            Some((1970, 10, 16))
        );
        assert_eq!(
            reads("16.10.70", DateOrder::Dmy, 2060),
            Some((2070, 10, 16))
        );
    }

    #[test]
    fn what_is_no_date_is_refused() {
        for text in [
            "",
            "16",
            "Feb 30",
            "31.4.2026",
            "16.10.202",
            "16.10.2026.1",
            "someday 3",
        ] {
            assert_eq!(reads(text, DateOrder::Dmy, 2026), None, "{text}");
        }
    }
}
