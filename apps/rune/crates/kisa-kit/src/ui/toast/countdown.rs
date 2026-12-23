//! The bar and the number of a toast that counts down.

use crate::font;
use crate::island::still;
use crate::look::Look;
use crate::spinner::spinner;
use crate::theme::pct;
use rune::{Easing, El, Transition, Tween, el, row, text};
use std::time::Duration;

/// Size of a digit's box, `text-[22px]` in Geist Mono.
const DIGIT: (f32, f32) = (13.2, 22.0);
/// How far past the number's line a digit fades out as it rolls by.
const FADE: f32 = 6.0;
const ROLL: f32 = 0.9;

/// A deadline of the wall clock.
pub(super) struct Countdown {
    ends_at: i64,
    seconds: i64,
    length: Duration,
    /// Runs by itself in the renderer, so that it costs no view.
    bar: Tween<f32>,
}

impl Countdown {
    pub(super) fn new(length: Duration, now: i64) -> Self {
        let ends_at = now + i64::try_from(length.as_millis()).unwrap_or(i64::MAX / 2);
        Self {
            ends_at,
            seconds: seconds_left(ends_at, now),
            length,
            bar: Tween::linear(0.0, 1.0, length),
        }
    }

    /// `true` when the number changed.
    pub(super) fn tick(&mut self, now: i64) -> bool {
        let seconds = seconds_left(self.ends_at, now);
        std::mem::replace(&mut self.seconds, seconds) != seconds
    }

    /// When the number changes next.
    pub(super) fn next_change(&self, now: i64) -> Option<i64> {
        (self.seconds > 0).then(|| {
            let left = self.ends_at - now;
            match left % 1000 {
                _ if left <= 0 => now,
                0 => now + 1000,
                part => now + part,
            }
        })
    }

    pub(super) fn bar(&self, look: Look) -> El {
        let bar = el()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(pct(look.theme.foreground, 0.06))
            .origin(0.0, 0.5)
            .inert()
            .a11y_hidden();
        if look.motion.off() {
            // Without animations it moves on with the number.
            #[expect(clippy::cast_precision_loss, reason = "a few seconds")]
            let left = self.seconds as f32 / self.length.as_secs_f32();
            return bar.live_w_frac(&rune::Live::new((1.0 - left).clamp(0.0, 1.0)));
        }
        bar.live_w_frac(&self.bar)
    }

    /// The seconds left, and a spinner once none is left.
    pub(super) fn number(&self, look: Look) -> El {
        let place = row().min_w(28.0).center().a11y_hidden();
        if self.seconds <= 0 {
            return place.child(spinner(look, 24.0).color(look.theme.popover_foreground));
        }
        let digits = self.seconds.to_string();
        let count = digits.len();
        place.children(
            digits
                .chars()
                .enumerate()
                .map(|(at, digit)| wheel(look, count - at, digit)),
        )
    }
}

fn seconds_left(ends_at: i64, now: i64) -> i64 {
    ((ends_at - now).max(0) + 999) / 1000
}

/// One place of the number. The digits come from above, as on a wheel that
/// turns down.
fn wheel(look: Look, place: usize, digit: char) -> El {
    let curve = look.motion.css_safe(ROLL, roll());
    let mut glyph = [0; 4];
    let face = text(digit.encode_utf8(&mut glyph).to_owned())
        .font(font::medium(font::px(22.0, DIGIT.1)).mono())
        .color(look.theme.popover_foreground);
    el().key(format!("place-{place}"))
        .w(DIGIT.0)
        .h(DIGIT.1 + 2.0 * FADE)
        .clip_fade_linear(0.0, FADE, 0.0, FADE)
        .animated_changes()
        .child(
            el().key(digit.to_string())
                .absolute(0.0, FADE)
                .transition(Transition::asymmetric(
                    Transition::offset(0.0, -DIGIT.1 - FADE),
                    Transition::offset(0.0, DIGIT.1 + FADE).fade_last(0.02),
                ))
                .transition_motion(curve, curve)
                .child(still(face)),
        )
}

/// The curve the number rolls on, as `number-flow` samples it.
fn roll() -> Easing {
    const VALUES: [f32; 90] = [
        0.0, 0.005, 0.019, 0.039, 0.066, 0.096, 0.129, 0.165, 0.202, 0.24, 0.278, 0.316, 0.354,
        0.39, 0.426, 0.461, 0.494, 0.526, 0.557, 0.586, 0.614, 0.64, 0.665, 0.689, 0.711, 0.731,
        0.751, 0.769, 0.786, 0.802, 0.817, 0.831, 0.844, 0.856, 0.867, 0.877, 0.887, 0.896, 0.904,
        0.912, 0.919, 0.925, 0.931, 0.937, 0.942, 0.947, 0.951, 0.955, 0.959, 0.962, 0.965, 0.968,
        0.971, 0.973, 0.976, 0.978, 0.98, 0.981, 0.983, 0.984, 0.986, 0.987, 0.988, 0.989, 0.99,
        0.991, 0.992, 0.992, 0.993, 0.994, 0.994, 0.995, 0.995, 0.996, 0.996, 0.9963, 0.9967,
        0.9969, 0.9972, 0.9975, 0.9977, 0.9979, 0.9981, 0.9982, 0.9984, 0.9985, 0.9987, 0.9988,
        0.9989, 1.0,
    ];
    static STOPS: [[f32; 2]; VALUES.len()] = {
        let mut stops = [[0.0; 2]; VALUES.len()];
        let mut at = 0;
        while at < VALUES.len() {
            #[expect(clippy::cast_precision_loss, reason = "ninety stops")]
            {
                stops[at] = [at as f32 / (VALUES.len() - 1) as f32, VALUES[at]];
            }
            at += 1;
        }
        stops
    };
    Easing::Piecewise(&STOPS)
}
