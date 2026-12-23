//! When a message may be scheduled for. A wrong answer sends mail at the wrong time, so a time
//! that does not exist or happens twice in the user's time zone is refused rather than moved.

use jiff::ToSpan;
use jiff::civil::{Date, DateTime, time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use kisa_contracts::EpochMs;

use crate::dates::timestamp;

const HALF_HOUR: i8 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulePreset {
    TomorrowMorning,
    TomorrowAfternoon,
    NextMondayMorning,
}

impl SchedulePreset {
    /// In the order the menu lists them.
    pub const ALL: [Self; 3] = [
        Self::TomorrowMorning,
        Self::TomorrowAfternoon,
        Self::NextMondayMorning,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::TomorrowMorning => "Tomorrow morning at 08:00",
            Self::TomorrowAfternoon => "Tomorrow afternoon at 13:00",
            Self::NextMondayMorning => "next Monday at 08:00",
        }
    }

    /// The moment it means, seen from `now`. On a Monday the next one is a week away.
    pub fn scheduled_at(self, now: EpochMs, time_zone: &TimeZone) -> EpochMs {
        let today = time_zone.to_datetime(timestamp(now)).date();
        let (days, hour) = match self {
            Self::TomorrowMorning => (1, 8),
            Self::TomorrowAfternoon => (1, 13),
            Self::NextMondayMorning => (7 - today.weekday().to_monday_zero_offset(), 8),
        };
        let day = today.saturating_add(days.days());

        instant(day.to_datetime(time(hour, 0, 0, 0)), time_zone)
    }
}

/// Why a chosen date and time cannot be scheduled, in the words the user sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleTimeError {
    #[error("Choose a date")]
    NoDate,
    #[error("Choose a valid time")]
    InvalidTime,
    #[error("That time does not exist in your current timezone")]
    Skipped,
    #[error("That time occurs twice in your current timezone; choose another time")]
    Repeated,
    #[error("Choose a time in the future")]
    Past,
}

/// Fixes a date and a time of day, written `HH:mm`, to one moment.
pub fn resolve_schedule_time(
    day: Option<Date>,
    time_of_day: &str,
    now: EpochMs,
    time_zone: &TimeZone,
) -> Result<EpochMs, ScheduleTimeError> {
    let day = day.ok_or(ScheduleTimeError::NoDate)?;
    let (hour, minute) = parse_time(time_of_day).ok_or(ScheduleTimeError::InvalidTime)?;
    let chosen = time_zone.to_ambiguous_timestamp(day.to_datetime(time(hour, minute, 0, 0)));

    match chosen.offset() {
        AmbiguousOffset::Unambiguous { .. } => {}
        AmbiguousOffset::Gap { .. } => return Err(ScheduleTimeError::Skipped),
        AmbiguousOffset::Fold { .. } => return Err(ScheduleTimeError::Repeated),
    }

    let scheduled_at = chosen
        .compatible()
        .map_err(|_| ScheduleTimeError::InvalidTime)?
        .as_millisecond();

    if scheduled_at <= now {
        return Err(ScheduleTimeError::Past);
    }

    Ok(scheduled_at)
}

/// `^([01]\d|2[0-3]):([0-5]\d)$`
fn parse_time(text: &str) -> Option<(i8, i8)> {
    let two_digits = |text: &str| {
        (text.len() == 2 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<i8>().ok())
            .flatten()
    };
    let (hour, minute) = text.split_once(':')?;
    let (hour, minute) = (two_digits(hour)?, two_digits(minute)?);

    (hour < 24 && minute < 60).then_some((hour, minute))
}

/// What the date and time picker opens with: the first half hour at least 30 minutes away.
pub fn initial_custom_schedule(now: EpochMs, time_zone: &TimeZone) -> EpochMs {
    let earliest = time_zone.to_datetime(timestamp(now.saturating_add(30 * 60_000)));
    let minute = earliest.date().at(earliest.hour(), earliest.minute(), 0, 0);
    let rounding = (HALF_HOUR - minute.minute() % HALF_HOUR) % HALF_HOUR;

    instant(minute.saturating_add(rounding.minutes()), time_zone)
}

/// The time zone's name for a tooltip such as "Dec 5, 2026, 3:04 PM (Europe/Berlin)".
pub fn time_zone_name(time_zone: &TimeZone) -> &str {
    time_zone.iana_name().unwrap_or("local time")
}

/// The moment a wall clock shows a time, as JavaScript's `Date` picks it: moved past a gap, and
/// the first of two.
fn instant(local: DateTime, time_zone: &TimeZone) -> EpochMs {
    time_zone
        .to_ambiguous_timestamp(local)
        .compatible()
        .unwrap_or(jiff::Timestamp::MAX)
        .as_millisecond()
}
