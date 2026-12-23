//! What time it is for the views, and in which language and zone to write it.
//!
//! Every date on screen comes from here, so that a scene shows the same dates each time it is
//! drawn.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kisa_contracts::EpochMs;
use kisa_shared::dates::{Dates, Locale};

#[derive(Clone, Debug)]
pub struct Clock {
    locale: Locale,
    /// `None` follows the computer's clock and time zone.
    fixed: Option<(EpochMs, TimeZone)>,
}

impl Clock {
    /// The computer's clock. `locale` is the system's language, which the app reads once.
    pub fn system(locale: Locale) -> Self {
        Self {
            locale,
            fixed: None,
        }
    }

    /// Stands still, for scenes and tests.
    pub fn fixed(at: EpochMs, time_zone: TimeZone, locale: Locale) -> Self {
        Self {
            locale,
            fixed: Some((at, time_zone)),
        }
    }

    pub fn now(&self) -> EpochMs {
        self.fixed
            .as_ref()
            .map_or_else(|| Timestamp::now().as_millisecond(), |(at, _)| *at)
    }

    /// Whether it stands still, as in scenes and tests. What is random then is not.
    pub fn is_fixed(&self) -> bool {
        self.fixed.is_some()
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    /// Writes dates for this user. Ask once per view and pass it on: the time zone is read anew,
    /// since it changes while the app runs.
    pub fn dates(&self) -> Dates {
        let time_zone = self
            .fixed
            .as_ref()
            .map_or_else(TimeZone::system, |(_, time_zone)| time_zone.clone());
        Dates::new(self.locale, time_zone)
    }

    /// What dates are written by: while it is the same, so is every date on screen. For the version
    /// of what is kept with `rune::memo`.
    pub fn stamp(&self) -> Stamp {
        let dates = self.dates();
        let now = self.now();
        let zone = dates.time_zone();
        let offset = Timestamp::from_millisecond(now).map(|now| zone.to_offset(now).seconds());
        Stamp {
            language: self.locale.tag(),
            zone: zone.iana_name().map(str::to_owned),
            offset: offset.unwrap_or_default(),
            today: dates.day(now),
        }
    }
}

/// See [`Clock::stamp`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    language: &'static str,
    zone: Option<String>,
    offset: i32,
    today: Date,
}
