//! Reading dates as JavaScript's `new Date(text)` does in V8, which read every date Kisa has
//! cached so far.
//!
//! The ids of messages without a `Message-ID` are made from their date, so a date read any other
//! way would give the same message a second id. This follows V8's parser rule by rule, including
//! what it lets pass: ISO dates first, then anything with a day, a month and perhaps a time in
//! it. `tests/fixtures/js-dates.json` holds what V8 itself answers.

mod scanner;

use jiff::civil;
use jiff::tz::TimeZone;
use kisa_contracts::EpochMs;

use scanner::{MAX_DIGITS, Scanner, Token, Word};

const MS_PER_DAY: i64 = 86_400_000;
/// The last time JavaScript can hold, in either direction from 1970.
const MAX_TIME: i64 = 8_640_000_000_000_000;

/// The date `text` names. One without a time zone is local time, in `local`.
pub(crate) fn parse(text: &str, local: &TimeZone) -> Option<EpochMs> {
    let mut scanner = Scanner::new(text);
    let mut date = Parts::default();

    let first = match date.read_iso(&mut scanner) {
        Iso::Date => return date.finish(local),
        Iso::Invalid => return None,
        Iso::Other(token) => token,
    };

    date.read_legacy(first, &mut scanner)?;
    date.finish(local)
}

/// What reading `text` as an ISO date came to.
enum Iso {
    /// It is one, to the end.
    Date,
    /// It began as one and broke off where nothing else may follow.
    Invalid,
    /// It is not one; the other rules go on from this token, with the numbers read so far.
    Other(Token),
}

#[derive(Default)]
struct Parts {
    day: Vec<i64>,
    named_month: Option<i64>,
    is_iso: bool,

    time: Vec<i64>,
    hour_offset: Option<i64>,

    zone_sign: Option<i64>,
    zone_hour: Option<i64>,
    zone_minute: Option<i64>,
}

impl Parts {
    fn read_iso(&mut self, scanner: &mut Scanner<'_>) -> Iso {
        if scanner.peek().is_sign() {
            let sign = scanner.next();
            let Some(year) = scanner.peek().fixed(6) else {
                return Iso::Other(sign);
            };
            scanner.next();
            let is_negative = sign == Token::Symbol('-');
            if is_negative && year == 0 {
                return Iso::Other(sign);
            }
            self.day.push(if is_negative { -year } else { year });
        } else if let Some(year) = scanner.peek().fixed(4) {
            scanner.next();
            self.day.push(year);
        } else {
            return Iso::Other(scanner.next());
        }

        for range in [1..=12, 1..=31] {
            if !scanner.skip('-') {
                break;
            }
            let Some(value) = scanner.peek().pair(range) else {
                return Iso::Other(scanner.next());
            };
            scanner.next();
            self.day.push(value);
        }

        if scanner.peek() == Token::Word(Word::TimeSeparator) {
            scanner.next();
            if self.read_iso_time(scanner).is_none() || scanner.peek() != Token::End {
                return Iso::Invalid;
            }
        } else if scanner.peek() != Token::End {
            return Iso::Other(scanner.next());
        }

        // A date alone is UTC; a date and time without a zone is local.
        if self.zone_hour.is_none() && self.time.is_empty() {
            self.set_zone(0);
        }
        self.is_iso = true;
        Iso::Date
    }

    fn read_iso_time(&mut self, scanner: &mut Scanner<'_>) -> Option<()> {
        let hour = scanner.next().pair(0..=24)?;
        self.time.push(hour);
        // 24:00 is allowed, but no other time in that hour.
        let highest = if hour == 24 { 0 } else { 59 };

        if !scanner.skip(':') {
            return None;
        }
        self.time.push(scanner.next().pair(0..=highest)?);

        if scanner.skip(':') {
            self.time.push(scanner.next().pair(0..=highest)?);

            if scanner.skip('.') {
                let Token::Number { value, length } = scanner.next() else {
                    return None;
                };
                if hour == 24 && value > 0 {
                    return None;
                }
                self.time.push(to_milliseconds(value, length));
            }
        }

        if matches!(scanner.peek(), Token::Word(Word::Zone { is_z: true, .. })) {
            scanner.next();
            self.set_zone(0);
        } else if scanner.peek().is_sign() {
            self.zone_sign = Some(to_sign(scanner.next()));
            let number = scanner.next();

            let (hour, minute) = if let Some(both) = number.fixed(4) {
                (both / 100, both % 100)
            } else {
                let hour = number.fixed(2)?;
                if !scanner.skip(':') {
                    return None;
                }
                (hour, scanner.next().fixed(2)?)
            };
            if hour > 23 || minute > 59 {
                return None;
            }
            self.zone_hour = Some(hour);
            self.zone_minute = Some(minute);
        }

        Some(())
    }

    fn read_legacy(&mut self, first: Token, scanner: &mut Scanner<'_>) -> Option<()> {
        let mut has_number = !self.day.is_empty();
        let mut token = first;

        while token != Token::End {
            match token {
                Token::Number { value, .. } => {
                    has_number = true;
                    self.read_number(value, scanner)?;
                }
                Token::Word(Word::HalfDay(hours)) if !self.time.is_empty() => {
                    self.hour_offset = Some(hours);
                }
                Token::Word(Word::Month(month)) => {
                    self.named_month = Some(month);
                    scanner.skip('-');
                }
                Token::Word(Word::Zone { hours, .. }) if has_number => self.set_zone(hours),
                Token::Word(_) => {
                    // Other words may come before the first number, apart from it.
                    if has_number || matches!(scanner.peek(), Token::Number { .. }) {
                        return None;
                    }
                }
                sign if sign.is_sign() && (self.is_utc() || !self.time.is_empty()) => {
                    self.read_offset(sign, scanner)?;
                    has_number = true;
                }
                Token::Symbol('+' | '-' | ')') if has_number => return None,
                _ => {}
            }

            token = scanner.next();
        }

        Some(())
    }

    fn read_number(&mut self, value: i64, scanner: &mut Scanner<'_>) -> Option<()> {
        if scanner.skip(':') {
            if scanner.skip(':') {
                if !self.time.is_empty() {
                    return None;
                }
                self.time.extend([value, 0]);
            } else {
                self.push_time(value)?;
                scanner.skip('.');
            }
        } else if scanner.skip('.') && self.is_time_expecting(value) {
            self.time.push(value);
            let Token::Number { value, length } = scanner.next() else {
                return None;
            };
            self.push_final_time(to_milliseconds(value, length));
        } else {
            self.read_plain_number(value, scanner)?;
        }

        Some(())
    }

    fn read_plain_number(&mut self, value: i64, scanner: &mut Scanner<'_>) -> Option<()> {
        if self.zone_hour.is_some() && self.zone_minute.is_none() && (0..60).contains(&value) {
            self.zone_minute = Some(value);
        } else if self.is_time_expecting(value) {
            self.push_final_time(value);
            let may_follow = match scanner.peek() {
                Token::End | Token::Space | Token::Word(Word::Zone { is_z: true, .. }) => true,
                token => token.is_sign(),
            };
            if !may_follow {
                return None;
            }
        } else {
            if self.day.len() == 3 {
                return None;
            }
            self.day.push(value);
            scanner.skip('-');
        }

        Some(())
    }

    /// An offset from UTC: `+1`, `-08`, `+0530` or `+05:30`. The number may be missing.
    fn read_offset(&mut self, sign: Token, scanner: &mut Scanner<'_>) -> Option<()> {
        self.zone_sign = Some(to_sign(sign));

        let (value, length) = match scanner.peek() {
            Token::Number { value, length } => {
                scanner.next();
                (value, length)
            }
            _ => (0, 0),
        };

        (self.zone_hour, self.zone_minute) = if scanner.peek() == Token::Symbol(':') {
            (Some(value), None)
        } else {
            match length {
                1 | 2 => (Some(value), Some(0)),
                3 | 4 => (Some(value / 100), Some(value % 100)),
                _ => return None,
            }
        };

        Some(())
    }

    fn set_zone(&mut self, hours: i64) {
        self.zone_sign = Some(if hours < 0 { -1 } else { 1 });
        self.zone_hour = Some(hours.abs());
        self.zone_minute = Some(0);
    }

    fn is_utc(&self) -> bool {
        self.zone_hour == Some(0) && self.zone_minute == Some(0)
    }

    /// Whether `value` can be the minute, second or millisecond that comes next.
    fn is_time_expecting(&self, value: i64) -> bool {
        match self.time.len() {
            1 | 2 => (0..60).contains(&value),
            3 => (0..1000).contains(&value),
            _ => false,
        }
    }

    fn push_time(&mut self, value: i64) -> Option<()> {
        if self.time.len() == 4 {
            return None;
        }
        self.time.push(value);
        Some(())
    }

    /// Nothing may be added to the time after this.
    fn push_final_time(&mut self, value: i64) {
        self.time.push(value);
        self.time.resize(4, 0);
    }

    fn finish(mut self, local: &TimeZone) -> Option<EpochMs> {
        let days = self.read_days()?;
        let time = self.read_time_of_day()?;
        let at = days.checked_mul(MS_PER_DAY)?.checked_add(time)?;

        let utc = match self.zone_sign {
            Some(sign) => {
                let hours = self.zone_hour.unwrap_or(0);
                let minutes = self.zone_minute.unwrap_or(0);
                at - sign * (hours * 3600 + minutes * 60) * 1000
            }
            None => to_utc(at, local)?,
        };

        (utc.abs() <= MAX_TIME).then_some(utc)
    }

    /// Days since 1970.
    fn read_days(&mut self) -> Option<i64> {
        if self.day.is_empty() {
            return None;
        }
        // A missing number counts as 1, a missing year too: V8 reads "3 Feb" as 3 February 2001.
        self.day.resize(3, 1);

        let [first, second, third] = self.day[..] else {
            return None;
        };
        let is_day = |value: i64| (1..=31).contains(&value);

        let (mut year, month, day) = match self.named_month {
            None if self.is_iso || !is_day(first) => (first, second, third),
            None => (third, first, second),
            Some(month) if !is_day(first) => (first, month, second),
            Some(month) => (second, month, first),
        };

        if !self.is_iso {
            year += match year {
                0..=49 => 2000,
                50..=99 => 1900,
                _ => 0,
            };
        }
        if !(1..=12).contains(&month) || !is_day(day) {
            return None;
        }

        // A day the month does not have runs on into the next month.
        Some(days_to_month(year, month) + day - 1)
    }

    fn read_time_of_day(&mut self) -> Option<i64> {
        self.time.resize(4, 0);
        let [mut hour, minute, second, millisecond] = self.time[..] else {
            return None;
        };

        if let Some(offset) = self.hour_offset {
            if hour > 12 {
                return None;
            }
            hour = hour % 12 + offset;
        }

        let is_time = hour < 24 && minute < 60 && second < 60 && millisecond < 1000;
        let is_midnight = hour == 24 && minute == 0 && second == 0 && millisecond == 0;

        (is_time || is_midnight)
            .then_some(((hour * 60 + minute) * 60 + second) * 1000 + millisecond)
    }
}

fn to_sign(token: Token) -> i64 {
    if token == Token::Symbol('-') { -1 } else { 1 }
}

/// The digits after the point as thousandths, cut off after three.
fn to_milliseconds(value: i64, length: usize) -> i64 {
    match length {
        1 => value * 100,
        2 => value * 10,
        3 => value,
        _ => {
            // Only nine digits were kept.
            let extra = u32::try_from(length.min(MAX_DIGITS) - 3).unwrap_or(0);
            value / 10_i64.pow(extra)
        }
    }
}

/// Days from 1970 to the first of a month, in the calendar as it is counted today, for any year.
fn days_to_month(year: i64, month: i64) -> i64 {
    // Years counted from March, so that the leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era - 719_468
}

/// Local time as UTC. A time the clocks skipped is read with the offset before the change, and
/// one they showed twice is the first of the two, in JavaScript as here.
fn to_utc(local_ms: i64, zone: &TimeZone) -> Option<i64> {
    /// The calendar, weekdays included, repeats after this many days: 400 years.
    const CYCLE: i64 = 146_097;
    /// The start of the year 1 and the end of 9999, in days since 1970.
    const RANGE: std::ops::Range<i64> = -719_162..2_932_532;

    let day = local_ms.div_euclid(MS_PER_DAY);
    // Years no calendar library counts get the rules of one in the same place of the cycle.
    let cycles = if day < RANGE.start {
        (RANGE.start - day - 1).div_euclid(CYCLE) + 1
    } else if day >= RANGE.end {
        -(day - RANGE.end).div_euclid(CYCLE) - 1
    } else {
        0
    };
    let days = i32::try_from(day + cycles * CYCLE).ok()?;
    let time = jiff::SignedDuration::from_millis(local_ms.rem_euclid(MS_PER_DAY));
    let at = civil::date(1970, 1, 1)
        .checked_add(jiff::Span::new().try_days(days).ok()?)
        .ok()?
        .to_datetime(civil::Time::midnight())
        .checked_add(time)
        .ok()?;
    let timestamp = zone.to_ambiguous_timestamp(at).compatible().ok()?;

    Some(timestamp.as_millisecond() - cycles * CYCLE * MS_PER_DAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dates as mail carries them, damaged ones and random mixtures of their pieces, each with
    /// what V8 answers in that time zone.
    #[test]
    fn dates_are_read_as_v8_reads_them() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/js-dates.json"))
                .expect("the fixture is JSON");
        let mut wrong = Vec::new();
        let mut read = 0;

        for (zone, cases) in fixture.as_object().expect("zones") {
            let local = TimeZone::get(zone).expect("a known zone");

            for case in cases.as_array().expect("cases") {
                let text = case[0].as_str().expect("text");
                let expected = case[1].as_i64();
                read += usize::from(expected.is_some());

                if parse(text, &local) != expected {
                    wrong.push((zone.clone(), text.to_owned(), expected, parse(text, &local)));
                }
            }
        }

        assert!(read > 100, "the fixture holds dates that can be read");
        assert!(wrong.is_empty(), "read differently: {wrong:#?}");
    }
}
