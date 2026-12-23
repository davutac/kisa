//! Dates and times as Kisa writes them, in the user's language and time zone.
//!
//! Mail dates follow desktop mail convention: the closer a message is, the less of its date is
//! worth reading. Distances are calendar days rather than elapsed hours, so a message from 23:50
//! reads "Yesterday" at 00:10.

mod date_fns;
mod locale;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use kisa_contracts::EpochMs;

pub(crate) use date_fns::format_pattern;
use locale::Format;
pub use locale::Locale;

/// The days before today that are named by their weekday alone.
const WEEKDAY_WINDOW_DAYS: i64 = 6;

/// Writes dates in one language and time zone. Make a new one when either changes.
///
/// "Now" is passed in rather than read, so that a list draws every row against one moment and a
/// test against a fixed one.
#[derive(Clone, Debug)]
pub struct Dates {
    locale: Locale,
    time_zone: TimeZone,
}

impl Dates {
    pub fn new(locale: Locale, time_zone: TimeZone) -> Self {
        Self { locale, time_zone }
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub fn time_zone(&self) -> &TimeZone {
        &self.time_zone
    }

    /// For lists: today's time, then "Yesterday", a weekday, or a date.
    pub fn mail_date(&self, at: EpochMs, now: EpochMs) -> String {
        self.mail_day(at, now).unwrap_or_else(|| self.time(at))
    }

    /// For a single message: as [`Self::mail_date`], with the time on every day.
    pub fn detailed_mail_date(&self, at: EpochMs, now: EpochMs) -> String {
        let time = self.time(at);

        match self.mail_day(at, now) {
            Some(day) => format!("{day}, {time}"),
            None => time,
        }
    }

    /// The day part of a mail date, or `None` when it falls on today.
    fn mail_day(&self, at: EpochMs, now: EpochMs) -> Option<String> {
        let (day, today) = (self.day(at), self.day(now));
        let offset = days_between(today, day);

        if offset == 0 {
            return None;
        }

        Some(self.nearby_or(offset, at, |is_past_week| {
            if is_past_week {
                Format::Weekday
            } else if day.year() == today.year() {
                Format::MonthDay
            } else {
                Format::YearDate
            }
        }))
    }

    /// A heading for the day a list's mail arrived on, spelled out in full: "Today", "Yesterday",
    /// a weekday for the week behind us, then a date.
    pub fn day_heading(&self, at: EpochMs, now: EpochMs) -> String {
        let (day, today) = (self.day(at), self.day(now));

        self.nearby_or(days_between(today, day), at, |is_past_week| {
            if is_past_week {
                Format::LongWeekday
            } else if day.year() == today.year() {
                Format::LongMonthDay
            } else {
                Format::LongYearDate
            }
        })
    }

    /// "Yesterday", "Today" or "Tomorrow", else the format chosen by whether the day is one of the
    /// week behind us. Only there does a bare weekday read unambiguously.
    fn nearby_or(&self, offset: i64, at: EpochMs, choose: impl Fn(bool) -> Format) -> String {
        match self.locale.nearby_day(offset) {
            Some(name) => name.to_owned(),
            None => self.format(choose((-WEEKDAY_WINDOW_DAYS..0).contains(&offset)), at),
        }
    }

    /// The calendar day a time falls on, for grouping a list by day.
    pub fn day(&self, at: EpochMs) -> Date {
        self.local(at).date()
    }

    /// The full date and time, for a tooltip: "Saturday, December 5, 2026 at 3:04 PM".
    pub fn exact(&self, at: EpochMs) -> String {
        self.format(Format::Exact, at)
    }

    /// "Dec 5, 2026, 3:04 PM": scheduled mail, stashed drafts, forwarded messages.
    pub fn date_time(&self, at: EpochMs) -> String {
        self.format(Format::DateTime, at)
    }

    /// "December 2026", for how far back an index has reached.
    pub fn month(&self, at: EpochMs) -> String {
        self.format(Format::MonthYear, at)
    }

    /// "3:04 PM"
    pub fn time(&self, at: EpochMs) -> String {
        self.format(Format::Time, at)
    }

    /// "Dec 5, 2026", for the `date` template variable.
    pub(crate) fn medium_date(&self, at: EpochMs) -> String {
        self.format(Format::MediumDate, at)
    }

    /// The `time` template variable.
    pub(crate) fn short_time(&self, at: EpochMs) -> String {
        self.format(Format::ShortTime, at)
    }

    fn local(&self, at: EpochMs) -> DateTime {
        self.time_zone.to_datetime(timestamp(at))
    }

    fn format(&self, format: Format, at: EpochMs) -> String {
        self.locale.format(format, self.local(at))
    }
}

/// A sender chooses the date on a message, so one past year 9999 shows as the last day there is.
pub(crate) fn timestamp(at: EpochMs) -> Timestamp {
    Timestamp::from_millisecond(at).unwrap_or(if at < 0 {
        Timestamp::MIN
    } else {
        Timestamp::MAX
    })
}

fn days_between(from: Date, to: Date) -> i64 {
    to.duration_since(from).as_hours() / 24
}
