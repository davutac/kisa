//! Progress as a bar and as a ring.

use crate::island::still;
use crate::look::Look;
use crate::motion::{TW_OUT, pulse};
use rune::{Color, El, Transition, el};

/// Seconds the bar takes to a new value.
const SECS: f32 = 0.3;

fn described(track: El, name: String, value: Option<f32>) -> El {
    let track = track.role("progressbar").label(name);
    match value {
        Some(value) => track.range_value(f64::from(value.clamp(0.0, 1.0)) * 100.0, 0.0, 100.0),
        None => track,
    }
}

/// A bar of a known width, so that it can grow in points.
pub struct ProgressBar {
    name: String,
    value: Option<f32>,
    width: f32,
    height: f32,
    track: Option<Color>,
}

impl ProgressBar {
    /// `value` runs from 0 to 1; `None` while there is nothing to count yet.
    pub fn new(name: impl Into<String>, value: Option<f32>, width: f32) -> Self {
        Self {
            name: name.into(),
            value,
            width,
            height: 4.0,
            track: None,
        }
    }

    pub const fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub const fn track(mut self, track: Color) -> Self {
        self.track = Some(track);
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let corner = self.height / 2.0;
        let bar = el().h(self.height).radius(corner).fill(theme.primary);
        let bar = match self.value {
            Some(value) => bar
                .key("bar")
                .animated_changes()
                .transition(Transition::none())
                .animated_width(
                    self.width * value.clamp(0.0, 1.0),
                    look.motion.css_safe(SECS, TW_OUT),
                ),
            None => pulse(bar.key("bar-pulse").w(self.width), look.motion),
        };
        let track = el()
            .size(self.width, self.height)
            .clip_rounded(corner)
            .fill(self.track.unwrap_or(theme.muted))
            .child(bar);
        described(track, self.name, self.value)
    }
}

/// A ring of `size` in one ink over a quarter of that ink. Without a value a
/// quarter of it turns. A new value lands at once.
pub fn progress_ring(
    look: Look,
    name: impl Into<String>,
    value: Option<f32>,
    size: f32,
    ink: Color,
) -> El {
    let half = size / 2.0;
    let share = value.unwrap_or(0.25).clamp(0.0, 1.0);
    let disc = || {
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(half)
    };
    let clear = ink.alpha(0.0);
    let arc = disc().conic_gradient(
        [0.5, 0.5],
        0.0,
        [(0.0, ink), (share, ink), (share, clear), (1.0, clear)],
    );
    let arc = match (value, look.motion.spin()) {
        (None, Some(spin)) => arc.key("arc-turning").looping(spin),
        _ => arc.key("arc"),
    };
    let ring = el()
        .size(size, size)
        // The mask of the source: open to 60% of the radius, closed at 62%.
        .cutout_circles([([half, half], half * 0.6, half * 0.62)])
        .child(disc().fill(ink.alpha(ink.a * 0.25)))
        .child(arc);
    described(still(ring), name.into(), value)
}
