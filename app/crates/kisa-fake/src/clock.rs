//! The fake's time.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kisa_contracts::EpochMs;

/// When the reference captures were taken: 22 December 2026, 16:23 in Berlin. The newest message
/// is a minute older, which their "16:22" shows.
pub const REFERENCE_NOW: EpochMs = 1_797_952_980_000;

/// Where the fake's time starts. Either way [`advance`](crate::FakeKisaService::advance) moves it
/// further on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeClock {
    /// Stands still between calls, so the same steps always draw the same screen.
    Fixed(EpochMs),
    /// Follows the computer's clock.
    System,
}

pub(crate) struct Clock {
    source: FakeClock,
    advanced: i64,
}

impl Clock {
    pub fn new(source: FakeClock) -> Self {
        Self {
            source,
            advanced: 0,
        }
    }

    pub fn now(&self) -> EpochMs {
        let base = match self.source {
            FakeClock::Fixed(at) => at,
            FakeClock::System => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, to_millis),
        };

        base.saturating_add(self.advanced)
    }

    /// Moves on to `at`. Time never goes back.
    pub fn advance_to(&mut self, at: EpochMs) {
        self.advanced += (at - self.now()).max(0);
    }
}

pub(crate) fn to_millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}
