//! What months and days are called in the user's language, for picking a date and a time.

use jiff::civil::{Date, date};
use jiff::tz::TimeZone;
use kisa_contracts::EpochMs;
use kisa_kit::ui::date_picker::{DateLabels, DateValue};
use kisa_kit::ui::time_input::HourCycle;
use kisa_shared::dates::{Dates, Locale};

const DAY: EpochMs = 24 * 60 * 60 * 1000;

pub(super) fn labels(locale: Locale) -> DateLabels {
    let dates = Dates::new(locale, TimeZone::UTC);
    // The fourth of January 2026 is a Sunday.
    let days: [String; 7] = std::array::from_fn(|at| {
        let day = noon(date(2026, 1, 4)) + DAY * EpochMs::try_from(at).unwrap_or_default();
        weekday(&dates, day)
    });
    let months: [String; 12] = std::array::from_fn(|at| {
        let month = i8::try_from(at + 1).unwrap_or(1);
        name_in(&dates.month(noon(date(2026, month, 1))))
    });
    let (titles, spoken) = (dates.clone(), dates);
    DateLabels::new()
        .months(months)
        .weekdays_full(days)
        .format_month_title(move |month, _| titles.month(noon(to_civil(month.first_day()))))
        .format_day_label(move |day, _| {
            let at = noon(to_civil(day));
            // Seen from two years on, a day is written with its year.
            let written = spoken.day_heading(at, at + 730 * DAY);
            format!("{}, {written}", weekday(&spoken, at))
        })
}

pub(super) fn hour_cycle(locale: Locale) -> HourCycle {
    let evening = date(2026, 1, 4).at(22, 0, 0, 0);
    let shown = Dates::new(locale, TimeZone::UTC).time(at_utc(evening));
    if shown.contains("22") {
        HourCycle::H24
    } else {
        HourCycle::H12
    }
}

/// A day of the week behind is written as its weekday alone.
fn weekday(dates: &Dates, at: EpochMs) -> String {
    dates.day_heading(at, at + 3 * DAY)
}

/// The month without its year. Where months are numbered there is no name, and none is needed.
fn name_in(month: &str) -> String {
    month
        .split(|letter: char| !letter.is_alphabetic())
        .max_by_key(|word| word.chars().count())
        .unwrap_or_default()
        .to_owned()
}

fn to_civil(day: DateValue) -> Date {
    super::schedule::to_civil(day).unwrap_or_default()
}

fn noon(day: Date) -> EpochMs {
    at_utc(day.at(12, 0, 0, 0))
}

fn at_utc(at: jiff::civil::DateTime) -> EpochMs {
    TimeZone::UTC
        .to_timestamp(at)
        .map(jiff::Timestamp::as_millisecond)
        .unwrap_or_default()
}
