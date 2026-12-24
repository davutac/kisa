//! App updates.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    Available {
        version: String,
    },
    /// Build it with [`UpdateStatus::downloading`], which keeps `percent` within 0 to 100.
    Downloading {
        percent: u8,
        version: String,
    },
    Ready {
        version: String,
    },
    /// This build cannot update itself.
    Unsupported,
}

impl UpdateStatus {
    /// Rounds and clamps the progress an updater reports.
    pub fn downloading(percent: f64, version: impl Into<String>) -> Self {
        // The clamp makes the cast exact; NaN casts to 0.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let percent = percent.round().clamp(0.0, 100.0) as u8;
        Self::Downloading {
            percent,
            version: version.into(),
        }
    }
}
